//! Offline comparison of Pascal shader pairs previously used at a draw.

use std::collections::{BTreeSet, HashSet};
use std::path::Path;

use anyhow::{Context, Result, anyhow, bail};
use larp_shader::emit::{self, HostShader, host::Host, validator::Validator};

pub fn audit(
    catalog: &Path,
    meshes: &[String],
    limit: usize,
    pipelines: bool,
    output: Option<&Path>,
    archive: Option<&Path>,
    split: bool,
) -> Result<()> {
    if limit == 0 || meshes.iter().any(|mesh| {
        mesh.is_empty() || mesh.len() > 16 || !mesh.bytes().all(|c| c.is_ascii_hexdigit())
    }) {
        bail!("choose a positive limit and mesh hash prefixes of up to 16 hexadecimal digits");
    }
    let meshes: Vec<_> = meshes.iter().map(|mesh| mesh.to_ascii_lowercase()).collect();
    emit::set_host_max_wave(32);
    let path = Validator::default_path();
    let mut validator = Validator::load(path.as_deref()).map_err(|error| anyhow!(error))?;
    let host = pipelines.then(Host::new).transpose().map_err(|error| anyhow!(error))?;
    let mut selected = 0usize;
    let mut failed = 0usize;
    let mut hashes = BTreeSet::new();
    larp_hle::visit_drawn_mesh_pairs(catalog, |key, (mesh, ms), (pixel, ps)| {
        if selected == limit || !(meshes.is_empty() || meshes.iter().any(|prefix| mesh.starts_with(prefix))) {
            return;
        }
        selected += 1;
        hashes.extend([mesh.to_owned(), pixel.to_owned()]);
        let result = compare(ms, ps, &mut validator, host.as_ref(), output.map(|dir| dir.join(key)).as_deref(), split);
        match result {
            Ok((before, after)) => println!("{key} mesh={mesh} pixel={pixel} bytes/group={before}->{after} passed"),
            Err(error) => {
                failed += 1;
                eprintln!("{key} mesh={mesh} pixel={pixel} failed: {error:#}");
            }
        }
    }).with_context(|| format!("reading the pipeline catalog at {}", catalog.display()))?;
    if selected == 0 {
        bail!("no matching mesh/pixel pairs were found among previously drawn pipelines");
    }
    println!("{}/{} shader pairs passed", selected - failed, selected);
    if let Some(archive) = archive {
        locate_shaders(archive, &hashes)?;
    }
    if failed != 0 {
        bail!("{failed} shader pair(s) failed");
    }
    Ok(())
}

fn locate_shaders(archive: &Path, hashes: &BTreeSet<String>) -> Result<()> {
    if std::fs::metadata(archive)?.len() > crate::offline::shader::MAX_FILE {
        bail!("shader archive exceeds the offline reader's file limit");
    }
    let bytes = std::fs::read(archive).with_context(|| format!("reading {}", archive.display()))?;
    let mut found = HashSet::new();
    for record in larp_game::sgd5::records(&bytes) {
        let Some(container) = record.unpack() else { continue };
        let hash = blake3::hash(&container).to_hex();
        let hash = &hash.as_str()[..16];
        if hashes.contains(hash) {
            found.insert(hash.to_owned());
            // Mandy's shader_carve index starts at the printable entry
            // name. Its pattern may include the printable length byte.
            let nul = record.offset - 6;
            let start = if bytes[nul] == 0 {
                nul - bytes[..nul].iter().rev().take(200).take_while(|b| b.is_ascii_graphic()).count()
            } else {
                nul
            };
            println!(
                "archive shader={hash} entry={start:#x} marker={:#x} name={}",
                record.offset, record.name.unwrap_or("?"),
            );
        }
    }
    for hash in hashes.iter().filter(|hash| !found.contains(*hash)) {
        println!("archive shader={hash} not found");
    }
    Ok(())
}

fn compare(
    mesh: &[u8],
    pixel_container: &[u8],
    validator: &mut Validator,
    host: Option<&Host>,
    output: Option<&Path>,
    split: bool,
) -> Result<(u32, u32)> {
    let (mut reference_cs, before) = emit::translate_mesh_compute(mesh, true)?;
    let mut reference_vs = emit::mesh_compute_vertex(mesh, before)?;
    let mut pixel = emit::translate_with_ray_queries(pixel_container, false)?;
    let (mut linked_cs, mut linked_vs, after) = if split {
        emit::translate_split_mesh(mesh)?
    } else {
        emit::translate_linked_mesh(mesh, &pixel)?
    };
    let (mut reference_gs, mut linked_gs) = if emit::triangle::needs_barycentrics(&pixel.dxil) {
        pixel = emit::triangle::with_triangle_inputs(|| emit::translate_with_ray_queries(pixel_container, false))?;
        (
            emit::triangle::triangle_inputs_gs(&reference_vs.dxil, &pixel.dxil)?,
            emit::triangle::triangle_inputs_gs(&linked_vs.dxil, &pixel.dxil)?,
        )
    } else {
        (None, None)
    };
    for (name, shader) in [
        ("reference.cs", &mut reference_cs), ("reference.vs", &mut reference_vs),
        ("linked.cs", &mut linked_cs), ("linked.vs", &mut linked_vs), ("pixel.ps", &mut pixel),
    ] {
        validator.validate(&mut shader.dxil).map_err(|error| anyhow!("{name} validation: {error}"))?;
    }
    for (name, gs) in [("reference.gs", &mut reference_gs), ("linked.gs", &mut linked_gs)] {
        if let Some(gs) = gs {
            validator.validate(gs).map_err(|error| anyhow!("{name} validation: {error}"))?;
        }
    }
    if let Some(host) = host {
        check_pair(host, "reference", &reference_cs, &reference_vs, &pixel, reference_gs.as_deref())?;
        check_pair(host, "linked", &linked_cs, &linked_vs, &pixel, linked_gs.as_deref())?;
    }
    if let Some(output) = output {
        std::fs::create_dir_all(output)?;
        for (name, shader) in [
            ("reference.cs", &reference_cs), ("reference.vs", &reference_vs),
            ("linked.cs", &linked_cs), ("linked.vs", &linked_vs), ("pixel.ps", &pixel),
        ] {
            std::fs::write(output.join(format!("{name}.dxil")), &shader.dxil)?;
        }
        for (name, gs) in [("reference.gs", reference_gs), ("linked.gs", linked_gs)] {
            if let Some(gs) = gs {
                std::fs::write(output.join(format!("{name}.dxil")), gs)?;
            }
        }
    }
    let bytes = |layout: emit::MeshOutput| layout.primitives * 12;
    Ok(if split {
        (before.group_dwords() * 4 + bytes(before), bytes(after))
    } else {
        (before.group_dwords() * 4, after.group_dwords() * 4)
    })
}

fn check_pair(
    host: &Host,
    name: &str,
    compute: &HostShader,
    vertex: &HostShader,
    pixel: &HostShader,
    geometry: Option<&[u8]>,
) -> Result<()> {
    host.compute_pipeline(compute).map_err(|error| anyhow!("{name} compute PSO: {error}"))?;
    let root = host.root_signature(vertex, pixel).map_err(|error| anyhow!("{name} graphics root signature: {error}"))?;
    host.pipeline_with_geometry(&root, &vertex.dxil, &pixel.dxil, geometry)
        .map_err(|error| anyhow!("{name} graphics PSO: {error}"))?;
    Ok(())
}
