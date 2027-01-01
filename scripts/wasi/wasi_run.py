#!/usr/bin/env python3
"""Portable WASI acceptance runner (Windows, Linux and macOS).

Run existing smoke fixtures or the additional tracking-issue probes. The
probes are deliberately separate until their implementations work; failures
are reported and exit nonzero, never silently treated as expected passes.
"""

from __future__ import annotations

import argparse
import contextlib
import difflib
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

import wasi_imports_check

ROOT = Path(__file__).resolve().parents[2]
GAP_SAMPLES = [
    "language/array/array-methods", "language/string/string-methods", "language/scope/closures",
    "language/class/class-advanced", "language/map/map-set-extended", "language/json/json-advanced",
    "language/regex/regexp-advanced", "language/async/async-advanced", "language/error/error-extensions",
    "language/object/object-methods",
]
# Programs that collect while runtime loops, callbacks, recursion and exceptions
# hold values. The stress suite runs each with a collection at every allocation
# that may collect and with freed memory overwritten.
STRESS = [
    "language/function/gc/array-held-by-field-address", "language/function/gc/recursion-collects",
    "language/function/gc/callbacks-collect",
    "language/function/gc/callback-results-held-by-runtime",
    "language/scope/closures", "language/string/string-methods", "language/map/map-set-extended",
    "language/error/error-extensions",
]
# The archive that `wasi_image_selftest.py` builds reads them, the shipped one does not:
# name its directory in PERRY_RUNTIME_DIR.
STRESS_KNOBS = {"PHEAP_STRESS": "everyalloc", "PHEAP_POISON": "1"}
# Without the stack scan, and without the handles of runtime frames, a value in
# use is freed: at least one program of the suite must then fail.
STRESS_CONTROLS = ["nostack", "nohandles"]
CORE_ACCEPTANCE = {"bytes", "date", "filesystem", "gc", "tagged_values", "timer"}
# The two output flavours. `p2` is a component (`--target wasi`); `p1` is a core
# module that imports only `wasi_snapshot_preview1` (`--target wasi --wasi-preview 1`) and
# needs wasmtime's exception-handling proposal switched on.
TARGETS = {"p2": ["wasi"], "p1": ["wasi", "--wasi-preview", "1"]}
WASMTIME_FLAGS = {"p2": [], "p1": ["-W", "exceptions=y"]}


def check_imports(wasm: Path, allow_perry_net: bool = False,
                  allow_perry_host: bool = False) -> tuple[bool, str]:
    """A linked P1 module may import nothing but the functions of
    `wasi_snapshot_preview1`, each with its standard signature; a module built
    with `PERRY_WASM_NET=1` may also import the `perry_net` functions, and one
    built with `PERRY_WASM_DISCARD=1` `perry_host.discard_pages`.

    A component (or anything that is not a core module) is rejected, so a
    wrongly wrapped output cannot pass.
    """
    report = io.StringIO()
    with contextlib.redirect_stdout(report):
        try:
            ok = wasi_imports_check.check(wasm, allow_perry_net, allow_perry_host) == 0
        except ValueError as exc:
            print(f"{wasm}: {exc}")
            ok = False
    return ok, report.getvalue()


def normalized(data: bytes) -> str:
    return data.decode("utf-8", errors="replace").replace("\r\n", "\n")


def run_case(perry: Path, wasmtime: str, source: Path, output: Path,
             timeout: int, expected_output: str | None = None,
             keep_intermediates: bool = False, flavour: str = "p2",
             knobs: dict[str, str] | None = None, report_time_limits: bool = False) -> dict:
    name = source.stem
    wasm = output / f"{name}.wasm"
    wasm.unlink(missing_ok=True)
    config_path = source.with_suffix(".json")
    config = json.loads(config_path.read_text()) if config_path.exists() else {}
    result = {"name": name, "stage": "compile", "passed": False}
    env = dict(os.environ, PERRY_NO_AUTO_OPTIMIZE="1", PERRY_NO_CACHE="1")
    command = [str(perry), "compile", str(source), "--target", *TARGETS[flavour], "-o", str(wasm)]
    if keep_intermediates:
        # Keep all diagnostic inputs inside this case's retained output tree.
        # PERRY_SAVE_LL does not switch away from the in-process LLVM backend.
        temporary = output.resolve() / "intermediates"
        temporary.mkdir(exist_ok=True)
        env.update(TMPDIR=str(temporary), TMP=str(temporary), TEMP=str(temporary),
                   PERRY_SAVE_LL=str(output.resolve() / "ir"))
        command.append("--keep-intermediates")
    try:
        compiled = subprocess.run(
            command,
            cwd=output, env=env, capture_output=True, timeout=timeout)
        (output / f"{name}.compile.log").write_bytes(compiled.stdout + compiled.stderr)
        result["compile_status"] = compiled.returncode
        if compiled.returncode or not wasm.is_file():
            result["detail"] = normalized(compiled.stderr)[-4000:]
            return result
        if flavour == "p1":
            result["stage"] = "imports"
            imports_ok, imports_report = check_imports(wasm)
            (output / f"{name}.imports.log").write_text(imports_report, encoding="utf-8")
            if not imports_ok:
                result["detail"] = imports_report[-4000:]
                return result
        result["stage"] = "run"
        # `peer` names a host-side helper in the fixtures' _helpers directory that
        # runs beside the guest; the words of its first output line (the ports it
        # bound) are appended to the program arguments.
        peer = None
        peer_args: list[str] = []
        if "peer" in config:
            peer = subprocess.Popen([sys.executable, str(source.parent / "_helpers" / config["peer"])],
                                    stdout=subprocess.PIPE, text=True)
            peer_args = peer.stdout.readline().split()
            if not peer_args:
                peer.kill()
                peer.wait()
                result["detail"] = f"peer {config['peer']} exited with {peer.returncode} before printing its ports"
                return result
        try:
            executed = subprocess.run(
                [wasmtime, "run", *WASMTIME_FLAGS[flavour], *knob_args(knobs or {}),
                 *config.get("wasmtime_args", []), str(wasm),
                 *config.get("program_args", []), *peer_args],
                cwd=output, capture_output=True, timeout=timeout,
                # `stdin` pipes the text to the program; without it the runner's own stdin is inherited.
                **({"input": config["stdin"].encode()} if "stdin" in config else {}))
        finally:
            if peer is not None:
                peer.kill()
                peer.wait()
        (output / f"{name}.stderr").write_bytes(executed.stderr)
        actual = normalized(executed.stdout) + f"exit {executed.returncode}\n"
        (output / f"{name}.stdout").write_text(actual, encoding="utf-8")
        # `time_limit` names the line that says whether the program met its time limit.
        limit = config.get("time_limit")
        if report_time_limits and limit and f"\n{limit} false\n" in actual:
            print(f"::warning::{name} missed its time limit, which decides nothing here: "
                  f"{normalized(executed.stderr).strip()}", flush=True)
            actual = actual.replace(f"\n{limit} false\n", f"\n{limit} true\n")
        expected = (expected_output if expected_output is not None
                    else normalized(source.with_suffix(".out").read_bytes()))
        result.update(run_status=executed.returncode, passed=actual == expected)
        if not result["passed"]:
            result["detail"] = "".join(difflib.unified_diff(
                expected.splitlines(True), actual.splitlines(True),
                fromfile="expected", tofile="actual")) + normalized(executed.stderr)[-4000:]
    except subprocess.TimeoutExpired:
        result["detail"] = f"{result['stage']} timed out after {timeout}s"
    except OSError as exc:
        result["detail"] = str(exc)
    return result


def knob_args(knobs: dict[str, str]) -> list[str]:
    return [arg for knob, value in knobs.items() for arg in ("--env", f"{knob}={value}")]


def breaks_without(control: str, wasmtime: str, wasm: Path, expected: str, timeout: int, flavour: str) -> bool:
    """Does the stressed program go wrong when the collector is not told `control`?"""
    knobs = STRESS_KNOBS | {"PHEAP_SABOTAGE": control}
    try:
        executed = subprocess.run(
            [wasmtime, "run", *WASMTIME_FLAGS[flavour], *knob_args(knobs), str(wasm)],
            cwd=wasm.parent, capture_output=True, timeout=timeout)
    except subprocess.TimeoutExpired:
        return False  # no verdict
    return normalized(executed.stdout) + f"exit {executed.returncode}\n" != expected


def main() -> int:
    # Compiler diagnostics may contain Unicode even in a legacy Windows
    # console. A diagnostic must not crash the runner before its JSON report.
    sys.stdout.reconfigure(errors="backslashreplace")
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("perry", type=Path)
    parser.add_argument("--wasmtime", default=os.environ.get("WASMTIME", "wasmtime"))
    parser.add_argument("--flavour", choices=sorted(TARGETS), default="p2",
                        help="p2: component via --target wasi; p1: core module via --target wasi --wasi-preview 1")
    parser.add_argument("--suite", choices=["smoke", "core", "acceptance", "gap", "gc-stress"], default="smoke")
    parser.add_argument("--node", default="node", help="pinned Node oracle for --suite gap and gc-stress")
    parser.add_argument("--filter", action="append", default=[], help="name substring; repeat to select a union")
    parser.add_argument("--timeout", type=int, default=120, help="seconds per compile/run")
    parser.add_argument("--output", type=Path, help="retain logs and JSON report here")
    parser.add_argument("--keep-intermediates", action="store_true",
                        help="retain compiler objects and IR inside --output for link diagnosis")
    parser.add_argument("--report-time-limits", action="store_true",
                        help="a missed time limit of a fixture is a warning, not a failure; its other output still decides")
    args = parser.parse_args()
    if args.keep_intermediates and args.output is None:
        parser.error("--keep-intermediates requires --output")
    if args.flavour == "p1" and args.suite == "core":
        parser.error("--suite core is a P2 set; use smoke, acceptance or gap with --flavour p1")
    fixtures = ROOT / "tests/integration/wasi" / ("smoke" if args.suite == "smoke" else "acceptance")
    if args.flavour == "p1" and args.suite == "acceptance":
        fixtures /= "p1"
    parity = {"gap": GAP_SAMPLES, "gc-stress": STRESS}.get(args.suite)
    sources = ([ROOT / "tests/parity" / f"{name}.ts" for name in parity]
               if parity else sorted(fixtures.glob("*.ts")))
    if args.suite == "core":
        missing = CORE_ACCEPTANCE - {p.stem for p in sources}
        if missing:
            parser.error(f"missing core fixtures: {', '.join(sorted(missing))}")
        sources = [p for p in sources if p.stem in CORE_ACCEPTANCE]
    sources = [p for p in sources if not args.filter or any(f in p.stem for f in args.filter)]
    if not sources:
        parser.error("no fixtures selected")
    if args.timeout <= 0:
        parser.error("--timeout must be positive")
    perry = args.perry.resolve()
    if not perry.is_file():
        parser.error(f"compiler not found: {perry}")
    if parity:
        required = "v" + (ROOT / ".node-version").read_text().strip().removeprefix("v")
        version = subprocess.check_output([args.node, "--version"], text=True).strip()
        if version != required:
            parser.error(f"Node oracle is {version}; expected {required} from .node-version")
    with tempfile.TemporaryDirectory(prefix="perry-wasi-") as temporary:
        output = args.output.resolve() if args.output else Path(temporary)
        output.mkdir(parents=True, exist_ok=True)
        # Each test gets its own cwd so preopen fixtures and emitted sidecars
        # cannot affect later tests. Paths containing spaces stay single argv.
        results = []
        stress = args.suite == "gc-stress"
        broken = dict.fromkeys(STRESS_CONTROLS, 0)
        for source in sources:
            case_output = output / source.stem
            case_output.mkdir(exist_ok=True)
            expected = None
            if parity:
                oracle = subprocess.run(
                    [args.node, "--experimental-strip-types", str(source)],
                    capture_output=True, timeout=args.timeout, cwd=case_output)
                if oracle.returncode:
                    # A failing oracle must not silently remove a test from
                    # coverage (CLAUDE.md's node_fail warning).
                    print(f"FAIL {source.stem}: Node oracle exited {oracle.returncode}")
                    results.append({"name": source.stem, "stage": "oracle", "passed": False})
                    continue
                expected = normalized(oracle.stdout) + "exit 0\n"
                (case_output / "oracle.stdout").write_text(expected, encoding="utf-8")
            result = run_case(perry, args.wasmtime, source, case_output, args.timeout, expected,
                              args.keep_intermediates, args.flavour, STRESS_KNOBS if stress else None,
                              args.report_time_limits)
            results.append(result)
            print(f"{'ok' if result['passed'] else 'FAIL'} {result['name']} ({result['stage']})", flush=True)
            if not result["passed"]:
                print(result.get("detail", ""), flush=True)
            elif stress:
                wasm = case_output / f"{source.stem}.wasm"
                for control in STRESS_CONTROLS:
                    broken[control] += breaks_without(control, args.wasmtime, wasm, expected,
                                                      args.timeout, args.flavour)
        if stress:
            # A stress run that nothing can turn red proves nothing.
            for control, count in broken.items():
                print(f"{'ok' if count else 'FAIL'} control {control}: {count} programs go wrong", flush=True)
                results.append({"name": f"control {control}", "stage": "control", "passed": count > 0})
        (output / "report.json").write_text(json.dumps(results, indent=2) + "\n", encoding="utf-8")
        passed = sum(r["passed"] for r in results)
        print(f"{passed}/{len(results)} passed")
        return 0 if passed == len(results) else 1


if __name__ == "__main__":
    sys.exit(main())
