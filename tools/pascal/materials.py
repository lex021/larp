"""Find stored material passes using a mesh/pixel pair from larp pascal-audit.

The archive offsets come from the audit's 'entry=' fields. Mandy's parser
interprets the layout for Xbox package version 1.0.2.1.
"""

import argparse
import json
from pathlib import Path
import sys


def load_parser(checkout):
    directory = checkout / "tools"
    if not (directory / "sgd5_effects.py").is_file():
        raise ValueError(f"{directory} does not contain Mandy's SGD5 parser")
    sys.path.insert(0, str(directory.resolve()))
    import sgd5_effects

    return sgd5_effects


def find_passes(stream, parser, layout, mesh_offsets, pixel_offsets):
    database, first_group, end = layout
    stream.seek(database)
    if stream.read(4) != b"SGD5":
        raise ValueError(f"expected a 1.0.2.1 SGD5 database at {database:#x}")
    stream.seek(first_group)
    groups = parser.program_groups(stream, end)
    count = parser.u32(stream.read(4))
    start = stream.tell()
    if start >= end:
        raise ValueError("missing effect region")
    data = stream.read(end - start)
    if len(data) != end - start:
        raise ValueError("truncated effect region")

    def ordinals(group, offsets):
        return {
            ordinal
            for ordinal, at in enumerate(groups[group])
            if any(abs(at - offset) <= 200 for offset in offsets)
            and parser.program_identity(stream, group, ordinal, at)["carve_offset"] in offsets
        }

    meshes = ordinals(0, mesh_offsets)
    pixels = ordinals(1, pixel_offsets)
    if not meshes or not pixels:
        return
    for effect in parser.effect_records(data, groups, count):
        for technique_index, (name, passes) in enumerate(parser.techniques(data, effect)):
            for pass_index, programs in enumerate(passes):
                pair = dict(programs)
                if pair.get(0) in meshes and pair.get(1) in pixels:
                    yield {
                        "effect": effect.name,
                        "effect_offset": hex(start + effect.start),
                        "technique": name,
                        "technique_index": technique_index,
                        "pass_index": pass_index,
                    }


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("archive", type=Path)
    cli.add_argument("--mandy", type=Path, required=True, help="local Mandy checkout")
    cli.add_argument("--mesh", type=lambda value: int(value, 0), action="append", required=True)
    cli.add_argument("--pixel", type=lambda value: int(value, 0), action="append", required=True)
    args = cli.parse_args()
    try:
        parser = load_parser(args.mandy)
        with args.archive.open("rb") as stream:
            matches = [
                match
                for layout in parser.DATABASES
                for match in find_passes(stream, parser, layout, set(args.mesh), set(args.pixel))
            ]
    except (ImportError, OSError, ValueError) as error:
        cli.error(str(error))
    print(json.dumps(matches, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
