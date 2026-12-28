#!/usr/bin/env python3
"""Shipped-size budget for `--target web` bundles.

Compiles a hello-world and docs/examples/ui/counter.ts, gzips every file of
each output directory and compares the sum with
benchmarks/gates/web_runtime_size_budget/budget.json. The hello-world is compiled
twice: "tiny" as a user gets it, with no runtime, and "hello" with
`--no-auto-optimize`, the smallest program that links the runtime.
"primitives" computes with numbers and strings, and links the runtime without
its object support.

  --check       fail when a bundle exceeds its budget by more than the
                tolerance (default)
  --update      lower the budgets to the measured sizes; never raises one
  --self-test   check the gate's own rules, no compiler needed
  --perry PATH  compiler to use (default: $PERRY_BIN, target/release/perry)

`PERRY_RUNTIME_DIR` names the directory of the wasm32-wasip1 runtime archive.

The compile never sees wasm-opt, whatever the machine has installed: it changes
the output by far more than the tolerance, so a budget would otherwise hold on
one machine only. `WASI_SDK_PATH` is passed through for a perry that has no
built-in wasm-ld.
"""
import argparse
import gzip
import json
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
HERE = ROOT / "benchmarks" / "gates" / "web_runtime_size_budget"
BUDGET = HERE / "budget.json"
# The bundle that links no runtime.
TINY = "tiny"
# name -> (source, the line `node perry-host.js` must print, or None for a
# program that needs a DOM; tests/web-runtime runs that one in browsers).
FIXTURES = {
    "hello": (HERE / "hello.ts", "hello, world\n"),
    TINY: (HERE / "hello.ts", "hello, world\n"),
    # Must not link the part of the runtime that works on objects.
    "primitives": (HERE / "primitives.ts", "111 5   1|  4|  9| ff 0.67\nQUICK 16 43\n"),
    "counter": (ROOT / "docs" / "examples" / "ui" / "counter.ts", None),
    # A keyed ForEach links perry-ui; a program that uses no http, net or worker feature must not
    # extract perry-stdlib or an ext crate through it.
    "keyed": (HERE / "keyed.ts", None),
}
# A bundle that lost its runtime is small too; these floors reject it.
MIN_BYTES = {"index.html": 100, "perry-host.js": 1_000, "wasm": 200_000}
# And a tiny module above this has linked one.
MAX_TINY_WASM = 4_096
TOOL_PATH = "/usr/bin:/bin"


class GateError(Exception):
    pass


def bundle_size(out: Path, stem: str) -> int:
    """Gzip bytes of the bundle in `out`, after proving it is a real one."""
    wasm_floor = 0 if stem == TINY else MIN_BYTES["wasm"]
    for name, floor in ((f"{stem}.wasm", wasm_floor),
                        ("perry-host.js", MIN_BYTES["perry-host.js"]),
                        ("index.html", MIN_BYTES["index.html"])):
        path = out / name
        if not path.is_file() or path.stat().st_size < floor:
            raise GateError(f"{stem}: {name} is missing or under {floor:,} bytes")
    module = (out / f"{stem}.wasm").read_bytes()
    if not module.startswith(b"\0asm"):
        raise GateError(f"{stem}: {stem}.wasm is not a WebAssembly module")
    if stem == TINY and len(module) > MAX_TINY_WASM:
        raise GateError(f"{stem}: {len(module):,} bytes of wasm: a constant program linked the runtime")
    return sum(len(gzip.compress(path.read_bytes(), 9, mtime=0))
               for path in sorted(out.rglob("*")) if path.is_file())


def judge(sizes: dict, budgets: dict, tolerance: float) -> list:
    """(name, size, limit, verdict, failed) per measured bundle."""
    rows = []
    for name, size in sizes.items():
        limit = budgets.get(name)
        if limit is None:
            rows.append((name, size, 0, "no budget: add it with --update", True))
        elif size > limit * (1 + tolerance / 100):
            rows.append((name, size, limit, "OVER BUDGET", True))
        elif size < limit * (1 - tolerance / 100):
            rows.append((name, size, limit, "under budget: tighten with --update", False))
        else:
            rows.append((name, size, limit, "ok", False))
    return rows


def lowered(sizes: dict, budgets: dict) -> dict:
    """The budgets after `--update`: new entries are added, none goes up."""
    return {name: min(size, budgets.get(name, size)) for name, size in sizes.items()}


def run(name: str, cmd: list, timeout: float, **options) -> subprocess.CompletedProcess:
    """`subprocess.run` whose failures to finish or to start fail the gate."""
    try:
        return subprocess.run(cmd, capture_output=True, text=True, timeout=timeout, **options)
    except subprocess.TimeoutExpired:
        raise GateError(f"{name}: {cmd[0]} did not finish within {timeout}s") from None
    except OSError as error:
        raise GateError(f"{name}: cannot run {cmd[0]}: {error}") from None


def measure(perry: str, name: str, source: Path, expected, work: Path) -> int:
    if not source.is_file():
        raise GateError(f"{name}: no fixture at {source}")
    copy = work / f"{name}.ts"
    shutil.copyfile(source, copy)
    env = {k: v for k, v in os.environ.items()
           if k not in ("PERRY_KEEP_SYMBOLS", "PERRY_DEBUG_SYMBOLS")}
    env["PATH"] = TOOL_PATH
    # A constant program links no runtime unless this flag asks for one.
    runtime = ["--no-auto-optimize"] if name == "hello" else []
    compiled = run(
        name, [perry, "compile", copy.name, "--target", "web", "-o", name, "--no-cache", *runtime],
        300, cwd=work, env=env)
    if compiled.returncode != 0:
        raise GateError(f"{name}: compile failed\n{compiled.stdout[-3000:]}{compiled.stderr[-3000:]}")
    if expected is not None:
        ran = run(name, ["node", "perry-host.js"], 60, cwd=work / name)
        if ran.returncode != 0 or ran.stdout != expected:
            raise GateError(f"{name}: the bundle did not run (exit {ran.returncode}): "
                            f"{ran.stdout!r} {ran.stderr[-2000:]}")
    return bundle_size(work / name, name)


def self_test() -> int:
    rows = judge({"a": 103, "b": 102, "c": 90, "d": 1}, {"a": 100, "b": 100, "c": 100}, 2.0)
    assert [r[4] for r in rows] == [True, False, False, True], rows
    assert lowered({"a": 90, "b": 110, "c": 5}, {"a": 100, "b": 100}) == {"a": 90, "b": 100, "c": 5}
    for cmd, timeout, reason in (
            ([sys.executable, "-c", "import time; time.sleep(30)"], 0.2, "did not finish"),
            (["/nonexistent/perry"], 5, "cannot run")):
        try:
            run("x", cmd, timeout)
        except GateError as error:
            assert str(error).startswith("x: ") and reason in str(error), error
        else:
            raise AssertionError(f"accepted a command that {reason}")
    with tempfile.TemporaryDirectory() as tmp:
        out = Path(tmp)
        good = {"x.wasm": b"\0asm" + b"x" * MIN_BYTES["wasm"],
                "perry-host.js": b"h" * MIN_BYTES["perry-host.js"],
                "index.html": b"i" * MIN_BYTES["index.html"]}
        for name, data in good.items():
            (out / name).write_bytes(data)
        assert bundle_size(out, "x") > 0
        for name, broken in (("x.wasm", b"\0asm"), ("x.wasm", b"y" * MIN_BYTES["wasm"]),
                             ("perry-host.js", b""), ("index.html", None)):
            (out / name).unlink()
            if broken is not None:
                (out / name).write_bytes(broken)
            try:
                bundle_size(out, "x")
            except GateError:
                pass
            else:
                raise AssertionError(f"accepted a broken {name}")
            (out / name).write_bytes(good[name])
        (out / f"{TINY}.wasm").write_bytes(good["x.wasm"])
        try:
            bundle_size(out, TINY)
        except GateError as error:
            assert "linked the runtime" in str(error), error
        else:
            raise AssertionError("accepted a tiny bundle with a runtime")
        (out / f"{TINY}.wasm").write_bytes(b"\0asm")
        assert bundle_size(out, TINY) > 0
    print("web_runtime_size_budget self-test: ok")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--check", action="store_true")
    mode.add_argument("--update", action="store_true")
    mode.add_argument("--self-test", action="store_true")
    parser.add_argument("--perry", default=os.environ.get("PERRY_BIN", str(ROOT / "target/release/perry")))
    args = parser.parse_args()
    if args.self_test:
        return self_test()
    sdk = os.environ.get("WASI_SDK_PATH")
    searched = os.pathsep.join([*([str(Path(sdk) / "bin")] if sdk else []), TOOL_PATH])
    if shutil.which("wasm-opt", path=searched):
        print(f"FAIL: wasm-opt is in {searched}; the budgets are measured without it")
        return 1
    if "PERRY_RUNTIME_DIR" in os.environ:
        os.environ["PERRY_RUNTIME_DIR"] = str(Path(os.environ["PERRY_RUNTIME_DIR"]).resolve())
    perry = str(Path(args.perry).resolve())
    budget = json.loads(BUDGET.read_text()) if BUDGET.exists() else {"tolerance_pct": 2.0, "max_gzip_bytes": {}}
    try:
        with tempfile.TemporaryDirectory(prefix="perry-web-size-") as tmp:
            sizes = {name: measure(perry, name, source, expected, Path(tmp))
                     for name, (source, expected) in FIXTURES.items()}
    except GateError as error:
        print(f"FAIL {error}")
        return 1

    if args.update:
        budget["max_gzip_bytes"] = lowered(sizes, budget["max_gzip_bytes"])
        BUDGET.write_text(json.dumps(budget, indent=2, sort_keys=True) + "\n")
    failed = False
    print(f"web size budget, gzip bytes, tolerance {budget['tolerance_pct']}%")
    for name, size, limit, verdict, bad in judge(sizes, budget["max_gzip_bytes"], budget["tolerance_pct"]):
        print(f"  {name:8} {size:>10,}  budget {limit:>10,}  {verdict}")
        failed |= bad
    if failed:
        print("\nThe shipped bundle grew: find what retains the new code. --update does not raise a budget.")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
