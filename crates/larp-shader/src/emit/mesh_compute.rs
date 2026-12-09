//! A vertex stage that pulls a compute mesh's packed triangle list.
use super::bitcode::{Attr, Bin, Cast, Term, V, pred};
use super::container::SigElement;
use super::shader::Shader;
use super::{HostShader, MeshOutput};
use crate::gfx10::{Fields, Operand};
use crate::io::{Input, Io, Target};
use crate::ir::{EXEC, Exit, Inst, M0, Program, Reg, VCC, Value};
use crate::resource::{Resources, Site, Source};
use crate::structure::{Atom, Bool, LaneExit, Structured};
use crate::{ShaderError, native::HwStage};
use std::collections::{HashMap, HashSet};

/// A split index is the launch's X group in the high bits and the vertex
/// lane in the low eight. It remains below the culled marker at D3D12 limits.
pub(super) const SPLIT_INDEX_SHIFT: u32 = 8;

pub(super) fn packed_dwords(elements: &[SigElement]) -> u32 {
    elements.iter().map(|element| u32::from(element.cols)).sum()
}

/// Backward slice of the vertex exports and their control flow. Every value
/// used by the VS must be reproducible by one arbitrary rasterizer lane.
pub(super) fn vertex_sites(
    p: &Program,
    io: &Io,
    st: &Structured,
    res: &Resources,
) -> Result<HashSet<Site>, ShaderError> {
    let unsupported = |offset, what| ShaderError::Unsupported { offset, what };
    if !st.wide.is_empty() || !st.left.is_empty() {
        return Err(unsupported(0, "split mesh: control flow needs the original wave"));
    }
    let reachable = crate::ir::reverse_postorder(&p.blocks);
    let mut defs = HashMap::new();
    let mut phis = HashMap::new();
    let mut conditions = Vec::new();
    for &b in &reachable {
        if let LaneExit::Branch { when, .. } = st.exits[b] {
            conditions.push(when);
        }
        for phi in &p.blocks[b].phis {
            phis.insert(phi.value, &phi.args[..]);
        }
        for (i, inst) in p.blocks[b].insts.iter().enumerate() {
            let name = inst.name();
            // Re-evaluating a read after compute is only valid if this
            // dispatch didn't change underlying title memory.
            if name.contains("atomic") || name.contains("store") || name.contains("gws")
                || matches!(inst.fields, Fields::Ds { gds: true, .. })
            {
                return Err(unsupported(inst.machine.offset, "split mesh: shader can write shared or title memory"));
            }
            for &(_, value) in &inst.writes {
                defs.insert(value, (b, i));
            }
        }
    }
    let mut live = HashSet::new();
    let mut pending = Vec::new();
    for e in &io.exports {
        if matches!(e.target, Target::Position(_) | Target::Param { .. }) {
            live.insert(e.site);
            pending.extend(e.values.into_iter().flatten());
            conditions.extend(st.guards[e.site.0][e.site.1]);
        } else if matches!(e.target, Target::PrimitiveParam { .. }) {
            return Err(unsupported(0, "split mesh: per-primitive attributes"));
        }
    }
    let uniform = |value| io.inputs.contains(&(value, Input::MeshGroup));
    let uniform_reads = super::lower::mesh_uniform_reads(p, st, res);
    let mut values = HashSet::new();
    let mut booleans = HashSet::<Bool>::new();
    loop {
        while let Some(condition) = conditions.pop() {
            if !booleans.insert(condition) { continue; }
            let Some((atom, lo, hi)) = st.bools.node(condition) else { continue };
            match atom {
                Atom::Lane(value) => pending.push(value),
                Atom::Uniform(value) if !st.scc_some.contains_key(&value) => pending.push(value),
                Atom::Phi(value) => {
                    let args = st.phi_masks.get(&value).ok_or_else(|| unsupported(0, "split mesh: unresolved mask join"))?;
                    conditions.extend(args);
                }
                Atom::Constant(_) => (),
                _ => return Err(unsupported(0, "split mesh: mask depends on other lanes")),
            }
            conditions.extend([lo, hi]);
        }
        let Some(value) = pending.pop() else { break };
        if !values.insert(value) { continue; }
        if let Some(args) = phis.get(&value) {
            pending.extend(*args);
            continue;
        }
        let Some(&(b, i)) = defs.get(&value) else { continue };
        if !live.insert((b, i)) { continue; }
        let inst = &p.blocks[b].insts[i];
        let name = inst.name();
        let independent = match &inst.fields {
            Fields::Valu(v) if name == "v_readfirstlane_b32" => {
                v.dpp.is_none() && v.sdwa.is_none() && (uniform_reads.contains(&(b, i))
                    || res.waterfall.reads.contains(&value)
                    || matches!(v.src.first(), Some(Operand::Vector { reg, .. })
                        if inst.read(Reg::V(*reg)).is_some_and(|source| uniform(source)
                            || uniform_mask_move(p, st, (b, i), defs.get(&source).copied()))))
            }
            Fields::Valu(v) => v.dpp.is_none() && !name.contains("readlane") && !name.contains("writelane")
                && !name.contains("readfirstlane") && !name.contains("permlane")
                && !name.contains("pk_mov")
                && !v.src.iter().any(|op| matches!(op, Operand::Scalar { code: EXEC | 127, .. })),
            Fields::Sop { .. } => !name.starts_with("s_bcnt") && !name.starts_with("s_ff")
                && !name.starts_with("s_wqm") && !name.starts_with("s_getreg")
                && !name.starts_with("s_setreg"),
            Fields::Smem { .. } => name.starts_with("s_load_") || name.starts_with("s_buffer_load_"),
            Fields::Buffer { lds: false, .. } => name.starts_with("buffer_load_") || name.starts_with("tbuffer_load_"),
            Fields::Flat { lds: false, .. } => name.starts_with("global_load_"),
            Fields::Image { .. } => name.starts_with("image_load")
                || matches!(name, "image_sample_l" | "image_sample_lz" | "image_sample_lz_o"),
            _ => false,
        };
        if !independent {
            return Err(unsupported(inst.machine.offset, name));
        }
        conditions.extend(st.guards[b][i]);
        // Resource tracking can follow a computed index back past copies
        // and joins. The chosen address may be read directly by lowering.
        let site = (b, i);
        for (_, address) in res.scalar.iter().filter(|(at, _)| *at == site) {
            pending.extend(address.dynamic);
        }
        for descriptor in res.descriptors.iter().filter(|d| d.site == site) {
            descriptor_values(&descriptor.source, res, &mut pending);
        }
        // The lowering consumes the boolean tracked for a conditional move.
        // A mask's defining SALU instructions can disappear independently of
        // the comparisons and conditions that provide the lane's bit.
        let select = match &inst.fields {
            Fields::Valu(v) if matches!(name, "v_cndmask_b32" | "v_cndmask_b16") => match v.src.get(2) {
                Some(&Operand::Scalar { code, .. }) => inst.read(Reg::S(code)).and_then(|value| {
                    st.masks.get(&value).map(|&mask| (code, mask))
                }),
                _ => None,
            },
            _ => None,
        };
        conditions.extend(select.map(|(_, mask)| mask));
        let explicit = crate::ir::operand_reads(p, inst);
        let keeps_old = st.guards[b][i].is_some()
            || matches!(&inst.fields, Fields::Valu(v) if v.sdwa.is_some());
        pending.extend(inst.reads.iter().filter_map(|&(reg, used)| {
            // The structured guard above already accounts for implicit EXEC.
            let explicit_exec = matches!(inst.fields, Fields::Sop { .. });
            let mask = select.is_some_and(|(code, _)| reg == Reg::S(code) || (p.wave64 && reg == Reg::S(code + 1)));
            (!mask && (!matches!(reg, Reg::S(EXEC | 127)) || explicit_exec) && (keeps_old || explicit.contains(&reg)))
                .then_some(used)
        }));
    }
    Ok(live)
}

fn descriptor_values(source: &Source, res: &Resources, pending: &mut Vec<Value>) {
    match source {
        Source::Loaded { load, .. } | Source::Fetched { load, .. } => {
            for (_, address) in res.scalar.iter().filter(|(site, _)| site == load) {
                pending.extend(address.dynamic);
            }
        }
        Source::Built { address, .. } => pending.extend(address.dynamic),
        Source::Constant(_) => (),
        Source::Phi { args, .. } | Source::Select { args, .. } | Source::Lanes { args, .. } => {
            match source {
                Source::Select { scc, .. } => pending.push(*scc),
                Source::Lanes { mask, .. } => pending.push(*mask),
                _ => (),
            }
            for source in args {
                descriptor_values(source, res, pending);
            }
        }
        Source::LanePhi { args, .. } => {
            for source in args.iter().flatten() {
                descriptor_values(source, res, pending);
            }
        }
    }
}

/// A compiler broadcasts a scalar boolean with s_cselect and then takes it
/// back to a scalar via v_cndmask and v_readfirstlane. It is safe to use the
/// lane's own result when every lane executes the move and predicate atoms
/// refer only to scalar conditions.
fn uniform_mask_move(p: &Program, st: &Structured, (block, read): Site, source: Option<Site>) -> bool {
    let Some((b, i)) = source else { return false };
    if b != block || st.guards[b][i].is_some() || st.guards[block][read].is_some() {
        return false;
    }
    let inst = &p.blocks[b].insts[i];
    let Fields::Valu(v) = &inst.fields else { return false };
    let [a, b, Operand::Scalar { code, .. }] = v.src.as_slice() else { return false };
    if inst.name() != "v_cndmask_b32" || v.dpp.is_some() || v.sdwa.is_some() {
        return false;
    }
    let scalar = |op| match op {
        Operand::Const(_) | Operand::Literal(_) => true,
        Operand::Scalar { code, dwords: 1 } => inst.read(Reg::S(code)).is_none_or(|value: Value|
            !st.masks.contains_key(&value) && !st.highs.contains_key(&value)),
        _ => false,
    };
    if !scalar(*a) || !scalar(*b) { return false; }
    let Some(low) = inst.read(Reg::S(*code)) else { return false };
    let high = p.wave64.then(|| inst.read(Reg::S(*code + 1))).flatten();
    if p.wave64 && high.is_none() { return false; }
    st.mask_bits(low, high).is_some_and(|mask| st.bools.support(mask).iter().all(|atom|
        matches!(atom, Atom::Uniform(value) if !st.scc_some.contains_key(value))))
}

pub(super) fn simplify_relative_reads(program: &mut Program) {
    if !program.wave64 {
        return;
    }
    for index in 0..program.blocks.len() {
        if let Some((read, entry, next)) = relative_read(program, index) {
            let block = &mut program.blocks[index];
            block.preds = vec![entry];
            block.phis.clear();
            block.insts = vec![read];
            block.exit = Exit::Jump(next);
        }
    }
}

/// A compiler-generated loop partitions EXEC by each lane's M0 index. Its
/// sole data effect is a register read in each originally active lane.
fn relative_read(program: &Program, index: usize) -> Option<(Inst, usize, usize)> {
    let block = &program.blocks[index];
    let Exit::Branch { taken, not_taken } = block.exit else { return None };
    let &[a, b] = block.preds.as_slice() else { return None };
    let entry = if a == index { b } else if b == index { a } else { return None };
    if taken != index || not_taken == index || entry == index {
        return None;
    }
    let [first, compare, save, set_index, read, retry, branch] = block.insts.as_slice() else {
        return None;
    };
    if [first, compare, save, set_index, read, retry, branch].map(Inst::name) != [
        "v_readfirstlane_b32", "v_cmp_eq_u32", "s_and_saveexec_b64", "s_mov_b32",
        "v_movrels_b32", "s_xor_b64", "s_cbranch_execnz",
    ] {
        return None;
    }

    let Fields::Valu(first_fields) = &first.fields else { return None };
    let &[Operand::Vector { reg: index_reg, dwords: 1 }] = first_fields.src.as_slice() else {
        return None;
    };
    let index_reg = Reg::V(index_reg);
    let lane_index = first.read(index_reg)?;
    let &[(Reg::S(scalar), first_value)] = first.writes.as_slice() else { return None };
    let Fields::Valu(compare_fields) = &compare.fields else { return None };
    if scalar >= VCC || compare_fields.dst != Some(Operand::Scalar { code: VCC, dwords: 2 })
        || first_fields.sdwa.is_some() || first_fields.dpp.is_some()
        || compare_fields.abs != 0 || compare_fields.neg != 0
        || compare_fields.sdwa.is_some() || compare_fields.dpp.is_some()
        || compare.read(Reg::S(scalar)) != Some(first_value)
        || compare.read(index_reg) != Some(lane_index)
        || set_index.read(Reg::S(scalar)) != Some(first_value)
        || read.read(Reg::S(M0))? != set_index.write(Reg::S(M0))?
    {
        return None;
    }
    let &[(destination @ Reg::V(_), result)] = read.writes.as_slice() else { return None };
    if index_reg == destination {
        return None;
    }
    let exec_operand = Operand::Scalar { code: EXEC, dwords: 2 };
    let mask_operand = Operand::Scalar { code: VCC, dwords: 2 };
    let Fields::Sop { dst: Some(dst), src, .. } = &retry.fields else { return None };
    if *dst != exec_operand || !src.contains(&exec_operand) || !src.contains(&mask_operand) {
        return None;
    }
    for dword in 0..2 {
        let exec = Reg::S(EXEC + dword);
        let mask = Reg::S(VCC + dword);
        let remaining = first.read(exec)?;
        let selected = save.write(exec)?;
        if save.read(mask)? != compare.write(mask)? || save.read(exec)? != remaining
            || read.read(exec)? != selected || retry.read(exec)? != selected
            || retry.read(mask)? != save.write(mask)? || branch.read(exec)? != retry.write(exec)?
        {
            return None;
        }
    }

    // Nothing outside this loop may observe the scalar index, the temporary
    // EXEC/VCC/SCC or a phi that disappears with the back edge.
    let removed: std::collections::HashSet<_> = block.phis.iter().map(|phi| phi.value)
        .chain(block.insts.iter().flat_map(|inst| inst.writes.iter().map(|&(_, value)| value)))
        .filter(|&value| value != result).collect();
    for (_, block) in program.blocks.iter().enumerate().filter(|(other, _)| *other != index) {
        if block.phis.iter().flat_map(|phi| &phi.args).any(|value| removed.contains(value))
            || block.insts.iter().flat_map(|inst| &inst.reads).any(|(_, value)| removed.contains(value))
        {
            return None;
        }
    }

    let mut direct = read.clone();
    for (reg, value) in &mut direct.reads {
        if *reg == Reg::S(M0) {
            *value = lane_index;
        } else if *reg == Reg::S(EXEC) || *reg == Reg::S(EXEC + 1) {
            *value = first.read(*reg)?;
        }
        if let Some(phi) = block.phis.iter().find(|phi| phi.value == *value) {
            *value = phi.args[usize::from(b == entry)];
        }
        if removed.contains(value) {
            return None;
        }
    }
    Some((direct, entry, not_taken))
}

#[test]
fn relative_read_uses_each_lanes_index_and_preserves_live_scalars() {
    let program = |after| {
        let words: [u32; 12] = [
            0xbe80047e, // s_mov_b64 s[0:1], exec
            0x7e040540, // v_readfirstlane_b32 s2, v64
            0x7d848002, // v_cmp_eq_u32 vcc, s2, v64
            0xbeea246a, // s_and_saveexec_b64 vcc, vcc
            0xbefc0302, // s_mov_b32 m0, s2
            0x7e7a8712, // v_movrels_b32 v61, v18
            0x89fe6a7e, // s_xor_b64 exec, exec, vcc
            0xbf89fff9, // s_cbranch_execnz back to v_readfirstlane
            0xbefe0400, // s_mov_b64 exec, s[0:1]
            after,
            0x7e00033d, // v_mov_b32 v0, v61
            0xbf810000, // s_endpgm
        ];
        let bytes: Vec<_> = words.into_iter().flat_map(u32::to_le_bytes).collect();
        crate::ir::build(&bytes, true, 80).unwrap()
    };
    let mut local = program(0xbf800000); // s_nop 0
    let index = local.blocks[1].insts[0].read(Reg::V(64)).unwrap();
    simplify_relative_reads(&mut local);
    let block = &local.blocks[1];
    assert_eq!(block.exit, Exit::Jump(2));
    assert_eq!(block.preds, [0]);
    assert!(block.phis.is_empty());
    assert_eq!(block.insts.len(), 1);
    assert_eq!(block.insts[0].read(Reg::S(M0)), Some(index));

    let mut escaped = program(0xbe830302); // s_mov_b32 s3, s2
    let original = escaped.clone();
    simplify_relative_reads(&mut escaped);
    assert_eq!(escaped, original);
}

pub(super) fn vertex(
    outputs: Vec<SigElement>,
    layout: MeshOutput,
) -> Result<HostShader, ShaderError> {
    if layout.primitives == 0
        || layout.vertices == 0
        || layout.vertex_dwords != packed_dwords(&outputs)
        || !outputs.iter().any(|e| e.kind == 3 && e.cols == 4)
        || outputs.iter().any(|e| e.comp == 1)
    {
        return Err(ShaderError::Malformed("invalid compute mesh vertex layout"));
    }
    let mut s = Shader::new(false);
    let b = s.entry;
    s.inputs.push(SigElement {
        name: "SV_VertexID".into(),
        index: 0,
        kind: 1,
        comp: 5,
        interp: 0,
        row: Some(0),
        col: 0,
        cols: 1,
        usage: 1,
        half: false,
    });
    let h = s.root_srv_handle(0);
    let z = s.m.i32(0);
    let col0 = s.m.i8(0);
    let undef = s.m.undef(s.t.i32);
    let id = s.op(
        b,
        "loadInput.i32",
        Attr::ReadNone,
        s.t.i32,
        4,
        &[z, z, col0, undef],
    );
    // Tagged indices are dword offsets into the bound scratch slice. The
    // original non-indexed draw has at most 65535 * 256 * 3 IDs.
    let tag = s.m.i32(super::MESH_VERTEX_TAG);
    let tag_bits = s.m.bin(b, Bin::And, id, tag);
    let indexed = s.m.cmp(b, pred::NE, tag_bits, z);
    let compact = s.m.new_block();
    let padded = s.m.new_block();
    let padded_vertex = s.m.new_block();
    let hidden = s.m.new_block();
    let visible = s.m.new_block();
    let dispatch = s.m.new_block();
    let marker = s.m.i32(super::MESH_CULLED_VERTEX);
    let culled = s.m.cmp(b, pred::EQ, id, marker);
    s.m.terminate(b, Term::CondBr(culled, hidden, dispatch));
    s.m.terminate(dispatch, Term::CondBr(indexed, compact, padded));

    let group_stride = s.m.i32(layout.group_dwords() * 4);
    let stride = s.m.i32(layout.vertex_dwords * 4);
    let four = s.m.i32(4);
    let tag_mask = s.m.i32(!super::MESH_VERTEX_TAG);
    let compact_offset = s.m.bin(compact, Bin::And, id, tag_mask);
    let compact_at = s.m.bin(compact, Bin::Mul, compact_offset, four);
    s.m.terminate(compact, Term::Br(visible));

    let b = padded;
    let per_group = s.m.i32(layout.primitives * 3);
    let group = s.m.bin(b, Bin::UDiv, id, per_group);
    let within_group = s.m.bin(b, Bin::URem, id, per_group);
    let three = s.m.i32(3);
    let tri = s.m.bin(b, Bin::UDiv, within_group, three);
    let corner = s.m.bin(b, Bin::URem, within_group, three);
    let group_base = s.m.bin(b, Bin::Mul, group, group_stride);
    let index_offset = s.m.bin(b, Bin::Mul, tri, four);
    let index_offset = s.m.bin(b, Bin::Add, group_base, index_offset);
    let load = |s: &mut Shader, block, at: V, cols: u8| {
        let ty = s.m.named_struct("dx.types.ResRet.i32", vec![s.t.i32; 5]);
        let mask = s.m.i8((1 << cols) - 1);
        s.op(
            block,
            "rawBufferLoad.i32",
            Attr::ReadOnly,
            ty,
            139,
            &[h, at, undef, mask, four],
        )
    };
    let record = load(&mut s, b, index_offset, 1);
    let packed = s.m.extract(b, record, 0);
    let culled = s.m.cmp(b, pred::EQ, packed, z);
    s.m.terminate(b, Term::CondBr(culled, hidden, padded_vertex));

    // A zero record is an unused or culled primitive. Keep its position
    // outside the frustum and avoid reading any of its vertex attributes.
    let b = padded_vertex;
    let ten = s.m.i32(10);
    let mask = s.m.i32(0x3ff);
    let shift = s.m.bin(b, Bin::Mul, corner, ten);
    let index = s.m.bin(b, Bin::LShr, packed, shift);
    let index = s.m.bin(b, Bin::And, index, mask);
    let local = s.m.bin(b, Bin::Mul, index, stride);
    let vertex_start = s.m.i32(layout.primitives * 4);
    let padded_at = s.m.bin(b, Bin::Add, group_base, local);
    let padded_at = s.m.bin(b, Bin::Add, padded_at, vertex_start);
    s.m.terminate(b, Term::Br(visible));
    let b = visible;
    let vertex = s.m.phi(b, s.t.i32);
    s.m.set_phi(vertex, vec![(compact_at, compact), (padded_at, padded_vertex)]);
    let mut values = Vec::new();
    for words in (0..layout.vertex_dwords).step_by(4) {
        let count = (layout.vertex_dwords - words).min(4) as u8;
        let offset = s.m.i32(words * 4);
        let at = s.m.bin(b, Bin::Add, vertex, offset);
        let packed = load(&mut s, b, at, count);
        values.extend((0..u32::from(count)).map(|col| s.m.extract(b, packed, col)));
    }
    // Xbox can pack float and integer attributes together. DXIL requires
    // one interpolation mode per row, and the PS determines interpolation.
    let flat_rows: std::collections::HashSet<_> = outputs
        .iter()
        .filter(|e| e.kind == 0 && e.comp != 9)
        .filter_map(|e| e.row)
        .collect();
    // Keep the original compute record offset for each element while
    // emitting the host signature in register and component order.
    let mut outputs: Vec<_> = outputs.into_iter().scan(0, |offset, element| {
        let start = *offset;
        *offset += u32::from(element.cols);
        Some((start, element))
    }).collect();
    outputs.sort_by_key(|(_, e)| (e.row.unwrap_or(u32::MAX), e.col));
    for (id, (record, el)) in outputs.iter_mut().enumerate() {
        el.usage = (1 << el.cols) - 1;
        // VS outputs carry the same semantics and register rows as the MS.
        el.interp = if el.kind == 0 && el.row.is_some_and(|row| flat_rows.contains(&row)) {
            1
        } else if el.comp == 9 && matches!(el.kind, 0 | 6 | 7) {
            2
        } else if el.kind == 0 {
            1
        } else {
            0
        };
        for col in 0..el.cols {
            let outside = if el.kind == 3 {
                s.m.i32(if col == 3 {
                    1.0f32.to_bits()
                } else {
                    2.0f32.to_bits()
                })
            } else {
                z
            };
            let word = values[(*record + u32::from(col)) as usize];
            for (block, value) in [(visible, word), (hidden, outside)] {
                let (op, value) = if el.comp == 9 {
                    ("storeOutput.f32", s.m.cast(block, Cast::Bitcast, value, s.t.f32))
                } else {
                    ("storeOutput.i32", value)
                };
                let args = [s.m.i32(id as u32), z, s.m.i8(col), value];
                s.op(block, op, Attr::NoUnwind, s.t.void, 5, &args);
            }
        }
    }
    s.outputs = outputs.into_iter().map(|(_, element)| element).collect();
    s.m.terminate(visible, Term::Ret);
    s.m.terminate(hidden, Term::Ret);
    Ok(HostShader {
        stage: HwStage::Vs,
        dxil: s.finish(),
        user_data: Vec::new(),
        samplers: Vec::new(),
        static_samplers: Vec::new(),
        root_cbvs: Vec::new(),
        root_srvs: vec![0],
        root_uavs: Vec::new(),
        root_indexed_views: Vec::new(),
        half_views: Vec::new(),
        half_accesses: 0,
        lds_meetings: [0; 2],
        constant_reads: Vec::new(),
        slot_views: Vec::new(),
    })
}
