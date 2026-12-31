#!/usr/bin/env python3
"""GC x representation-selection matrix.

Every program under tests/parity/**/gc/ and tests/parity/**/representation/ runs in every arm and
must give the reference output. An arm is a compile environment (one representation switched off,
or none) and a run environment. The checked arms collect often and run under both heap checkers:

  PHEAP_VERIFY=1   checks the whole heap at every refill and after every collection;
  PHEAP_POISON=1   makes the use of a freed cell stop the program.

A cell PASSES when the program exits with 0, prints the reference output and both checkers report.
The sabotage arms break the collector on purpose. Their cells are CAUGHT or MISSED, and each such
arm must be caught at least once over the corpus: a matrix that cannot see a broken collector says
nothing with its green cells.

The arms must also have run what they name. Over the whole corpus an arm that needs young
collections must have them in at least MIN_SHARE of its programs, and an arm that switches them off
must have full collections and no young one. `--shard N/M` runs one slice and leaves these corpus
rules to `--merge`, which refuses missing, doubled and incomplete shards.

A compiled program is deleted as soon as the last arm that runs it is done. The work folder is
removed at the end, on an error and on SIGTERM, SIGINT or SIGHUP; a signal also stops every process
the matrix started and leaves an incomplete report. The run refuses to compile with less than
MIN_FREE free in the temporary folder.

  gc_repsel_matrix.py [--perry BIN] [--arms pr|all|a,b] [--filter TEXT] [--shard N/M] [--json OUT]
  gc_repsel_matrix.py --merge --expect M --arms pr|all [--json OUT] REPORT...
  gc_repsel_matrix.py --list-arms | --self-test

Node is the reference, at the version .node-version names; a program with a file under
tests/parity/expected/ is compared with that file.
"""
from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(Path(__file__).resolve().parent))
import gc_corpus_sources  # noqa: E402

RUN_TIMEOUT = 300
COMPILE_TIMEOUT = 900
MIN_SHARE = 0.25
MIN_FREE = 3 * 1024 ** 3

# The processes in flight, each the leader of its own process group. STOPPING ends new starts.
LIVE: set = set()
LOCK = threading.Lock()
STOPPING = threading.Event()

CHECKERS = {"PHEAP_VERIFY": "1", "PHEAP_POISON": "1"}
# The smallest heap limit and the smallest young window (one region): collect often.
OFTEN = {"PERRY_GC_HEAP_LIMIT": "8", "PHEAP_YOUNG": "1"}
CHECKED = {**CHECKERS, **OFTEN}
# PHEAP_VERIFY walks the whole heap at every refill. For these programs that takes minutes, so they
# are checked at exit instead (PHEAP_EXIT_REPORT); freed cells are poisoned as everywhere.
VERIFY_AT_EXIT = {
    "language/array/gc/pop-while-marking",
    "language/function/gc/runtime-loops-collect",
    "language/loops/gc/number-over-reference-while-marking",
    "language/loops/gc/numeric-store-loop-while-marking",
    "language/object/gc/index-set-bounded-globalthis-ta-rooting",
    "language/object/gc/keyed-scalar-store-while-marking",
    "language/object/gc/late-key-fresh-object",
    "node-suite/stream/gc/user-callbacks-that-allocate",
}


def run_env(arm: str, test: str) -> dict:
    env = dict(ARMS[arm][1])
    if test in VERIFY_AT_EXIT and env.pop("PHEAP_VERIFY", None):
        env["PHEAP_EXIT_REPORT"] = "1"
    return env


# name: (compile environment, run environment, needs, in the pull-request set)
#   needs  young   young collections in MIN_SHARE of the programs
#          full    full collections in MIN_SHARE of the programs, and no young collection
#          caught  the collector is broken on purpose: at least one program must fail
#          none    a control without heap checkers
ARMS: dict[str, tuple[dict, dict, str, bool]] = {
    "shipped": ({}, {}, "none", True),
    "default": ({}, CHECKED, "young", True),
    "full_only": ({}, {**CHECKED, "PERRY_GEN_GC": "0"}, "full", True),
    "barriers_off": ({"PERRY_WRITE_BARRIERS": "0"},
                     {**CHECKED, "PERRY_WRITE_BARRIERS": "0"}, "full", False),
    "rep_i32_off": ({"PERRY_CANONICAL_I32_LOCALS": "0"}, CHECKED, "young", False),
    "rep_str_off": ({"PERRY_CANONICAL_STR_LOCALS": "0"}, CHECKED, "young", False),
    "rep_str_static_off": ({"PERRY_STATIC_STRING_LOWERING": "0"}, CHECKED, "young", False),
    "rep_ptr_shape_off": ({"PERRY_PTR_SHAPE_LOCALS": "0"}, CHECKED, "young", True),
    "rep_ptr_numarray_off": ({"PERRY_PTR_NUMARRAY_LOCALS": "0"}, CHECKED, "young", False),
    "rep_spec_abi_off": ({"PERRY_SPECIALIZED_ABI": "0"}, CHECKED, "young", False),
    "rep_int_valued_off": ({"PERRY_INT_VALUED_LOCALS": "0"}, CHECKED, "young", False),
    # The scan reads no stack word.
    "sabotage_nostack": ({}, {**CHECKED, "PHEAP_SABOTAGE": "nostack"}, "caught", True),
    # Stores of a young object into an old one are not remembered.
    "sabotage_remembered": ({}, {**CHECKED, "PHEAP_SABOTAGE": "remembered"}, "caught", True),
}


def select(arms: str) -> list[str]:
    if arms == "all":
        return list(ARMS)
    if arms == "pr":
        return [name for name, arm in ARMS.items() if arm[3]]
    names = [name for name in arms.split(",") if name]
    unknown = [name for name in names if name not in ARMS]
    if unknown or not names:
        raise SystemExit(f"unknown arm(s) {unknown or arms!r}; see --list-arms")
    return names


def judge(needs: str, rc: int, same: bool, err: str) -> dict:
    """The verdict on one run."""
    report = next((l for l in err.splitlines() if l.startswith("[pheap-exit] verify=ok")), "")
    count = {key: int(m[1]) if (m := re.search(rf" {key}=(\d+)", report)) else 0
             for key in ("youngs", "fulls")}
    why = ""
    if rc:
        why = "timed out" if rc == 124 else f"exit status {rc}"
        fatal = next((l for l in err.splitlines() if "FATAL" in l), "")
        why += f": {fatal[:160]}" if fatal else ""
    elif not same:
        why = "output differs from the reference"
    elif needs != "none" and not report:
        why = "no '[pheap-exit] verify=ok' line, so the heap was not checked"
    elif needs != "none" and not re.search(r"^\[poison\] freed_cells=", err, re.M):
        why = "no '[poison]' report, so freed cells were not poisoned"
    if needs == "caught":
        # A timeout shows nothing.
        result = "CAUGHT" if why and rc != 124 else "MISSED"
    else:
        result = "FAIL" if why else "PASS"
    return {"result": result, "why": why, **count}


def corpus_problems(cells: list[dict], arms: list[str]) -> list[str]:
    """What the matrix as a whole did not show."""
    out = [f"{c['test']} | {c['arm']}: {c['why']}" for c in cells if c["result"] == "FAIL"]
    for arm in arms:
        mine = [c for c in cells if c["arm"] == arm]
        needs = ARMS[arm][2]
        young = sum(c["youngs"] > 0 for c in mine)
        full = sum(c["fulls"] > 0 for c in mine)
        floor = max(1, int(len(mine) * MIN_SHARE))
        if needs == "caught" and not any(c["result"] == "CAUGHT" for c in mine):
            out.append(f"arm {arm}: the broken collector was caught by no program")
        if needs == "young" and young < floor:
            out.append(f"arm {arm}: young collections in {young} programs, needs {floor}")
        if needs == "full" and full < floor:
            out.append(f"arm {arm}: full collections in {full} programs, needs {floor}")
        if needs == "full" and young:
            out.append(f"arm {arm}: {young} programs ran a young collection, needs none")
    return out


def summary(cells: list[dict], arms: list[str]) -> str:
    rows = [f"{'arm':22}{'programs':>9}{'pass':>6}{'fail':>6}{'caught':>8}{'missed':>8}"
            f"{'young in':>10}{'full in':>9}"]
    for arm in arms:
        mine = [c for c in cells if c["arm"] == arm]
        n = {r: sum(c["result"] == r for c in mine) for r in ("PASS", "FAIL", "CAUGHT", "MISSED")}
        rows.append(f"{arm:22}{len(mine):9}{n['PASS']:6}{n['FAIL']:6}{n['CAUGHT']:8}{n['MISSED']:8}"
                    f"{sum(c['youngs'] > 0 for c in mine):10}{sum(c['fulls'] > 0 for c in mine):9}")
    return "\n".join(rows)


def finish(cells: list[dict], arms: list[str], shard: bool) -> int:
    print(summary(cells, arms))
    problems = corpus_problems(cells, arms)
    if shard:
        # One slice: only its failed cells count here.
        problems = [p for p in problems if not p.startswith("arm ")]
    for line in problems:
        print(f"FAIL {line}")
    print(f"gc representation matrix: {len(cells)} cells, {len(problems)} problem(s)"
          + (", corpus rules left to --merge" if shard else ""))
    return 1 if problems else 0


def kill_group(process: subprocess.Popen) -> None:
    try:
        if hasattr(os, "killpg"):
            os.killpg(process.pid, signal.SIGKILL)
        else:
            process.kill()
    except (ProcessLookupError, PermissionError):
        pass


def run(cmd: list[str], env: dict, timeout: int, out: Path, err: Path) -> int:
    with out.open("wb") as o, err.open("wb") as e:
        with LOCK:
            if STOPPING.is_set():
                raise SystemExit("interrupted")
            process = subprocess.Popen(cmd, stdout=o, stderr=e, stdin=subprocess.DEVNULL,
                                       env={**os.environ, **env}, cwd=ROOT, start_new_session=True)
            LIVE.add(process)
        try:
            return process.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            return 124
        finally:
            if process.returncode is None:
                kill_group(process)
                process.wait()
            with LOCK:
                LIVE.discard(process)


def folder_bytes(folder: Path) -> int:
    total = 0
    for base, _, names in os.walk(folder):
        for name in names:
            try:
                total += os.lstat(os.path.join(base, name)).st_size
            except FileNotFoundError:
                pass
    return total


def require_space(folder: Path) -> None:
    free = shutil.disk_usage(folder).free
    if free < MIN_FREE:
        raise SystemExit(f"only {free / 1024 ** 3:.1f} GB free in {folder}; the matrix needs "
                         f"{MIN_FREE / 1024 ** 3:.0f} GB (set TMPDIR to a larger disk)")


def clean_up_on_signal(work: Path, interrupted) -> None:
    """On SIGTERM, SIGINT and SIGHUP: stop every child, remove `work`, then exit."""
    def stop(number, _frame) -> None:
        STOPPING.set()
        # Only worker threads start processes, so this thread never holds LOCK here.
        with LOCK:
            running = list(LIVE)
        for process in running:
            kill_group(process)
        interrupted()
        for _ in range(50):
            shutil.rmtree(work, ignore_errors=True)
            if not work.exists():
                break
            time.sleep(0.1)
        print(f"gc representation matrix: stopped by signal {number}, work folder removed", flush=True)
        os._exit(128 + number)

    for name in ("SIGTERM", "SIGINT", "SIGHUP"):
        if hasattr(signal, name):
            signal.signal(getattr(signal, name), stop)


def reference(source: Path, out: Path) -> bool:
    """The reference output of `source`, written to `out`."""
    argv = re.search(r"^\s*//\s*parity-node-argv:\s*(.*)$", source.read_text(encoding="utf-8"), re.M)
    if run(["node", "--experimental-strip-types", *(argv[1].split() if argv else []), str(source)],
           {}, RUN_TIMEOUT, out, out.with_suffix(".err")):
        return False
    rel = source.relative_to(ROOT / "tests/parity").with_suffix(".txt")
    expected = ROOT / "tests/parity/expected" / rel
    if expected.is_file():
        out.write_bytes(expected.read_bytes())
    return True


def matrix(args: argparse.Namespace) -> int:
    arms = select(args.arms)
    perry = Path(args.perry).resolve()
    if not os.access(perry, os.X_OK):
        raise SystemExit(f"{perry} is not an executable")
    pinned = (ROOT / ".node-version").read_text().strip().lstrip("v")
    node = subprocess.run(["node", "--version"], capture_output=True, text=True).stdout.strip().lstrip("v")
    if node != pinned:
        message = f"node {node or '(none)'} but .node-version names {pinned}"
        if not args.any_node:
            raise SystemExit(message)
        print(f"warning: {message}")
    corpus = list(gc_corpus_sources.witnesses(ROOT))
    if stale := VERIFY_AT_EXIT - {name for name, _ in corpus}:
        raise SystemExit(f"VERIFY_AT_EXIT names no program: {sorted(stale)}")
    if args.filter:
        corpus = [(name, path) for name, path in corpus if args.filter in name]
    total = len(corpus)
    index, count = (int(n) for n in args.shard.split("/"))
    if not 1 <= index <= count:
        raise SystemExit(f"bad --shard {args.shard}")
    corpus = corpus[index - 1::count]
    if not corpus:
        raise SystemExit("no program selected")
    print(f"{len(corpus)} of {total} programs, {len(arms)} arms, {perry}", flush=True)

    done: dict[tuple[str, int], dict] = {}
    peak = [0]
    shard = {"index": index, "count": count, "corpus_total": total}

    def interrupted() -> None:
        if args.json:
            Path(args.json).write_text(json.dumps({"complete": False, "node": node, "arms": arms,
                "shard": shard, "cells": list(done.copy().values())}))

    with tempfile.TemporaryDirectory(prefix="perry-gcmatrix-") as tmp:
        work = Path(tmp)
        clean_up_on_signal(work, interrupted)
        require_space(work)
        groups = [dict(t) for t in dict.fromkeys(tuple(ARMS[a][0].items()) for a in arms)]

        def measure() -> None:
            size = folder_bytes(work)
            with LOCK:
                peak[0] = max(peak[0], size)

        def refer(i: int) -> bool:
            return reference(corpus[i][1], work / f"{i}.ref")

        def compile_one(g: int, i: int) -> str:
            require_space(work)
            log = work / f"{i}.{g}.log"
            rc = run([str(perry), "compile", str(corpus[i][1]), "-o", str(work / f"{i}.{g}.bin")],
                     groups[g], COMPILE_TIMEOUT, log, work / f"{i}.{g}.cerr")
            measure()
            if rc == 0:
                return ""
            text = log.read_text(errors="replace") + (work / f"{i}.{g}.cerr").read_text(errors="replace")
            lines = [l for l in text.splitlines() if "error" in l.lower()] or ["no error line"]
            return f"does not compile (status {rc}): {lines[0][:200]}"

        def cell(arm: str, i: int, g: int, failed: str) -> dict:
            cenv, _, needs, _ = ARMS[arm]
            renv = run_env(arm, corpus[i][0])
            base = {"test": corpus[i][0], "arm": arm, "compile_env": cenv, "run_env": renv}
            if failed:
                return {**base, "result": "FAIL", "why": failed, "youngs": 0, "fulls": 0}
            out, err = work / f"{i}.{arm}.out", work / f"{i}.{arm}.err"
            rc = run([str(work / f"{i}.{g}.bin")], renv, RUN_TIMEOUT, out, err)
            measure()
            verdict = judge(needs, rc, out.read_bytes() == (work / f"{i}.ref").read_bytes(),
                            err.read_text(errors="replace"))
            out.unlink()
            err.unlink()
            return {**base, **verdict}

        def unit(job: tuple[int, int]) -> None:
            """One compiled program: compile, run every arm that uses it, delete it."""
            g, i = job
            failed = compile_one(g, i)
            for arm in arms:
                if ARMS[arm][0] == groups[g]:
                    done[arm, i] = cell(arm, i, g, failed)
            for path in work.glob(f"{i}.{g}.*"):
                if path.is_dir():
                    shutil.rmtree(path)
                else:
                    path.unlink()

        with ThreadPoolExecutor(args.jobs) as pool:
            bad = [corpus[i][0] for i, ok in enumerate(pool.map(refer, range(len(corpus)))) if not ok]
            if bad:
                raise SystemExit(f"node cannot run {bad}: they would drop out of the matrix")
            jobs = [(g, i) for g in range(len(groups)) for i in range(len(corpus))]
            # The first compile alone builds the shared runtime archive.
            pool.submit(unit, jobs[0]).result()
            list(pool.map(unit, jobs[1:]))
        print(f"ran {len(jobs)} programs in {len(groups)} compile environments; "
              f"peak work folder size {peak[0] / 1024 ** 3:.2f} GB", flush=True)
        cells = [done[a, i] for a in arms for i in range(len(corpus))]

    if args.json:
        Path(args.json).write_text(json.dumps({"complete": True, "node": node, "arms": arms,
            "shard": shard, "cells": cells}))
    return finish(cells, arms, count > 1)


def merge(reports: list[dict], expect: int, arms: list[str]) -> list[dict]:
    """The cells of all shards; SystemExit when the shards are not one whole matrix."""
    indexes = sorted(r["shard"]["index"] for r in reports if r.get("complete"))
    if indexes != list(range(1, expect + 1)):
        raise SystemExit(f"complete shards {indexes}, needs 1..{expect}")
    if any(r["shard"]["count"] != expect or r["arms"] != arms for r in reports):
        raise SystemExit("the shards were run with other shard counts or arms")
    totals = {r["shard"]["corpus_total"] for r in reports}
    cells = [c for r in reports for c in r["cells"]]
    keys = {(c["test"], c["arm"]) for c in cells}
    tests = {c["test"] for c in cells}
    if len(totals) != 1 or len(tests) != next(iter(totals)):
        raise SystemExit(f"{len(tests)} programs in the shards, the corpus has {sorted(totals)}")
    if len(keys) != len(cells) or len(cells) != len(tests) * len(arms):
        raise SystemExit("a cell is missing or doubled")
    return cells


def self_test() -> int:
    good = "[poison] freed_cells=3\n[pheap-exit] verify=ok cells=1 fulls=1 map_calls=1 youngs=4\n"
    bad: list[str] = []

    def expect(label: str, want, got) -> None:
        if want != got:
            bad.append(f"{label}: wanted {want!r}, got {got!r}")

    for label, want, args in [
        ("a good run", "PASS", ("young", 0, True, good)),
        ("a wrong output", "FAIL", ("young", 0, False, good)),
        ("a crash", "FAIL", ("young", 139, True, good)),
        ("no heap report", "FAIL", ("young", 0, True, "[poison] freed_cells=3\n")),
        ("no poison report", "FAIL", ("young", 0, True, good.split("\n")[1])),
        ("a control without reports", "PASS", ("none", 0, True, "")),
        ("a caught sabotage", "CAUGHT", ("caught", 139, True, "")),
        ("a caught sabotage by output", "CAUGHT", ("caught", 0, False, good)),
        ("a missed sabotage", "MISSED", ("caught", 0, True, good)),
        ("a sabotage that timed out", "MISSED", ("caught", 124, True, "")),
    ]:
        expect(label, want, judge(*args)["result"])
    expect("counts", (4, 1), (lambda c: (c["youngs"], c["fulls"]))(judge("young", 0, True, good)))

    arms = ["default", "full_only", "sabotage_nostack"]

    def cell(test: str, arm: str, result: str, youngs: int, fulls: int) -> dict:
        return {"test": test, "arm": arm, "result": result, "why": "x", "youngs": youngs, "fulls": fulls}

    def table(**change) -> list[dict]:
        rows = {"default": ("PASS", 3, 0), "full_only": ("PASS", 0, 3), "sabotage_nostack": ("CAUGHT", 0, 0)}
        return [cell(t, a, *{**rows, **change}[a]) for t in ("a", "b") for a in arms]

    expect("a good matrix", 0, len(corpus_problems(table(), arms)))
    expect("failed cells", 2, len(corpus_problems(table(default=("FAIL", 3, 0)), arms)))
    expect("no young collection", 1, len(corpus_problems(table(default=("PASS", 0, 9)), arms)))
    expect("no full collection", 1, len(corpus_problems(table(full_only=("PASS", 0, 0)), arms)))
    expect("young in the full-only arm", 1, len(corpus_problems(table(full_only=("PASS", 1, 3)), arms)))
    expect("sabotage never caught", 1,
           len(corpus_problems(table(sabotage_nostack=("MISSED", 3, 0)), arms)))

    def shard(index: int, test: str) -> dict:
        return {"complete": True, "arms": arms, "shard": {"index": index, "count": 2, "corpus_total": 2},
                "cells": [c for c in table() if c["test"] == test]}

    def merged(*reports: dict) -> object:
        try:
            return len(merge(list(reports), 2, arms))
        except SystemExit:
            return "refused"

    expect("two shards", 6, merged(shard(1, "a"), shard(2, "b")))
    expect("a missing shard", "refused", merged(shard(1, "a")))
    expect("a doubled shard", "refused", merged(shard(1, "a"), shard(1, "a")))
    expect("a doubled program", "refused", merged(shard(1, "a"), shard(2, "a")))
    short = shard(2, "b")
    short["cells"] = short["cells"][1:]
    expect("a missing cell", "refused", merged(shard(1, "a"), short))
    expect("an interrupted shard", "refused", merged(shard(1, "a"), {**shard(2, "b"), "complete": False}))
    other = {**shard(2, "b"), "arms": arms[:2]}
    expect("other arms", "refused", merged(shard(1, "a"), other))
    for name in ("pr", "all"):
        needs = {ARMS[a][2] for a in select(name)}
        expect(f"the {name} set has every kind of arm", {"none", "young", "full", "caught"}, needs)

    for line in bad:
        print(f"self-test FAIL: {line}")
    print("gc_repsel_matrix self-test " + ("FAILED" if bad else "passed"))
    return 1 if bad else 0


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--perry", default="target/release/perry")
    ap.add_argument("--arms", default="pr", help="pr, all, or names separated by commas")
    ap.add_argument("--filter", help="only programs whose id contains this text")
    ap.add_argument("--shard", default="1/1")
    ap.add_argument("--jobs", type=int, default=os.cpu_count() or 4)
    ap.add_argument("--json", help="write the report here")
    ap.add_argument("--any-node", action="store_true", help="accept another node version (local runs)")
    ap.add_argument("--merge", action="store_true")
    ap.add_argument("--expect", type=int, default=1)
    ap.add_argument("--list-arms", action="store_true")
    ap.add_argument("--self-test", action="store_true")
    ap.add_argument("reports", nargs="*")
    args = ap.parse_args()
    if args.self_test:
        return self_test()
    if args.list_arms:
        for name, (cenv, renv, needs, pr) in ARMS.items():
            print(f"{name:22}{needs:8}{'pr' if pr else '':4}"
                  + " ".join(f"{k}={v}" for k, v in {**cenv, **renv}.items()))
        return 0
    if args.merge:
        arms = select(args.arms)
        cells = merge([json.loads(Path(p).read_text()) for p in args.reports], args.expect, arms)
        if args.json:
            Path(args.json).write_text(json.dumps({"complete": True, "arms": arms, "cells": cells}))
        return finish(cells, arms, False)
    return matrix(args)


if __name__ == "__main__":
    sys.exit(main())
