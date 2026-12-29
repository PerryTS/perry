#!/usr/bin/env python3
"""List the GC witnesses: the program cases in a `gc/` or `representation/` folder.

    gc_corpus_sources.py [--root DIR] [--folder gc|representation ...]

Prints `case id<TAB>path`, sorted by id. The folder is the registration: a case
under tests/parity/<root>/<subject>/.../gc/ reproduces a stale-root or collector
defect, one under representation/ a value-representation defect, and both run on
every arm of scripts/gc/gc_repsel_matrix.sh. A folder that lists nothing is an
error, so a moved corpus cannot read as a clean one.
"""

from __future__ import annotations

import argparse
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
import parity  # noqa: E402

FOLDERS = ("gc", "representation")


def witnesses(root: Path, folders: tuple[str, ...] = FOLDERS) -> list[tuple[str, Path]]:
    found = []
    for folder in folders:
        cases = [(parity.case_id(root, path), path)
                 for subject_root in parity.SUBJECT_ROOTS
                 for path in (root / "tests/parity" / subject_root).glob(f"*/**/{folder}/*")
                 if parity.is_case(root, path)]
        if not cases:
            raise ValueError(f"no program case in any tests/parity/<root>/<subject>/{folder}/ folder")
        found += cases
    return sorted(found)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--root", type=Path, default=Path.cwd())
    parser.add_argument("--folder", action="append", choices=FOLDERS)
    args = parser.parse_args()
    try:
        cases = witnesses(args.root, tuple(args.folder or FOLDERS))
    except ValueError as exc:
        print(f"::error::{exc}", file=sys.stderr)
        return 3
    for case_id, path in cases:
        print(f"{case_id}\t{path.relative_to(args.root).as_posix()}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
