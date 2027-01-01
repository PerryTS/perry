#!/usr/bin/env python3
"""Verdict logic for the parse-then-churn layout-state gate (#7647).

The fixture parses 4000 records eagerly (``PERRY_JSON_TAPE=0``), allocates garbage and reads every
record back. It runs under ``PHEAP_VERIFY=1`` and ``PHEAP_POISON=1``: a materialiser that leaves a
record's layout state wrong lets a child be freed, which the checkers or the read-back see.

A clean run is not enough, so four things are asserted:

  1. CORRECTNESS  exit 0, ``MISMATCHES 0`` and the success line.
  2. CHECKED      ``[pheap-exit] verify=ok`` and a ``[poison]`` report.
  3. LIVENESS     at least one collection ran and it freed cells.
  4. EAGERNESS    more cells are live at exit than in the same run with ``PERRY_JSON_TAPE=1``, by at
     least the record count: the switch changed which parser built the records.

Usage
-----
    gc_parse_churn_layout_check.py --exit-code N --stdout F --stderr F --lazy-stderr F --records N
    gc_parse_churn_layout_check.py --self-test
"""

from __future__ import annotations

import argparse
import re
import sys

SUCCESS_SENTINEL = "PARSE_CHURN_LAYOUT_GATE_OK"
MISMATCH_RE = re.compile(r"^MISMATCHES (\d+)$", re.MULTILINE)
EXIT_RE = re.compile(r"^\[pheap-exit\] verify=ok cells=(\d+)\b(.*)$", re.MULTILINE)
POISON_RE = re.compile(r"^\[poison\] freed_cells=(\d+)\b", re.MULTILINE)


def exit_report(stderr: str) -> tuple[int, int] | None:
    """(cells live at exit, collections) from the exit report."""
    match = EXIT_RE.search(stderr)
    if not match:
        return None
    collections = sum(int(n) for n in re.findall(r" (?:fulls|youngs)=(\d+)", match[2]))
    return int(match[1]), collections


def evaluate(exit_code: int, stdout: str, stderr: str, lazy_stderr: str, records: int) -> list[str]:
    """The problems of one run; empty when the gate passes."""
    problems = []
    if exit_code != 0:
        problems.append(f"the fixture exited with status {exit_code}")
    mismatches = MISMATCH_RE.search(stdout)
    if not mismatches or mismatches[1] != "0" or SUCCESS_SENTINEL not in stdout:
        problems.append("the read-back after the churn did not report MISMATCHES 0 and success")
    report = exit_report(stderr)
    if report is None:
        problems.append("no '[pheap-exit] verify=ok' line, so the heap was not checked")
        return problems
    cells, collections = report
    freed = POISON_RE.search(stderr)
    if not freed:
        problems.append("no '[poison]' report, so freed cells were not poisoned")
    if collections == 0 or (freed and int(freed[1]) == 0):
        problems.append("no collection freed a cell, so nothing was tested")
    lazy = exit_report(lazy_stderr)
    if lazy is None or cells - lazy[0] < records:
        problems.append(
            f"{cells} cells live at exit against {lazy[0] if lazy else 'no report'} with "
            f"PERRY_JSON_TAPE=1: the records were not parsed eagerly"
        )
    return problems


def self_test() -> int:
    good_out = f"MISMATCHES 0\n{SUCCESS_SENTINEL}\n"

    def err(cells: int, youngs: int = 2, freed: int = 9) -> str:
        return (f"[poison] freed_cells={freed} checked_slots=1\n"
                f"[pheap-exit] verify=ok cells={cells} old=0 fulls=0 youngs={youngs} remset_max=0\n")

    cases = [
        ("a clean run", True, (0, good_out, err(900), err(100), 400)),
        ("a crash", False, (139, good_out, err(900), err(100), 400)),
        ("a corrupted record", False, (0, "MISMATCHES 3\n", err(900), err(100), 400)),
        ("no heap report", False, (0, good_out, "[poison] freed_cells=9\n", err(100), 400)),
        ("no poison report", False, (0, good_out, err(900).splitlines()[1], err(100), 400)),
        ("no collection", False, (0, good_out, err(900, youngs=0), err(100), 400)),
        ("nothing freed", False, (0, good_out, err(900, freed=0), err(100), 400)),
        ("lazy records", False, (0, good_out, err(200), err(100), 400)),
        ("no lazy report", False, (0, good_out, err(900), "", 400)),
    ]
    bad = [label for label, passes, args in cases if (not evaluate(*args)) != passes]
    for label in bad:
        print(f"self-test FAIL: {label}")
    print("parse-churn checker self-test " + ("FAILED" if bad else "passed"))
    return 1 if bad else 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--self-test", action="store_true")
    parser.add_argument("--exit-code", type=int)
    parser.add_argument("--stdout")
    parser.add_argument("--stderr")
    parser.add_argument("--lazy-stderr")
    parser.add_argument("--records", type=int)
    args = parser.parse_args()
    if args.self_test:
        return self_test()
    if None in (args.exit_code, args.stdout, args.stderr, args.lazy_stderr, args.records):
        parser.error("--exit-code, --stdout, --stderr, --lazy-stderr and --records are required")

    def read(path: str) -> str:
        with open(path, encoding="utf-8", errors="replace") as handle:
            return handle.read()

    problems = evaluate(args.exit_code, read(args.stdout), read(args.stderr),
                        read(args.lazy_stderr), args.records)
    for problem in problems:
        print(f"FAIL: {problem}")
    if not problems:
        print("PASS: parse-then-churn layout-state gate is clean and its subject was live.")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
