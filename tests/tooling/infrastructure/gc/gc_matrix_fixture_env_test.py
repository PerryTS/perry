#!/usr/bin/env python3
"""Exercise matrix env dispatch with command probes, never GC acceptance.

Copies the original suffix fixture verbatim. The probes do not compile or run
TypeScript and emit no GC counters: moving cells must stay UNVER. Receipts
check the environment actually delivered to each compile/run command.
"""

from __future__ import annotations

import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile



ROOT = Path(__file__).resolve().parents[4]
TEST = "language/string/gc/string-suffix-cursor"
SOURCE = f"tests/parity/{TEST}.ts"
ARMS = "loop_polls,safepoint_minor,shipped_default,wb_off"


def real_fixture(case_id: str) -> Path:
    return ROOT / "tests/parity" / f"{case_id}.ts"


def assignments(text: str) -> dict[str, str]:
    return dict(word.split("=", 1) for word in text.split())


def run_probe(root: Path, matrix: str, metadata: str | None = None) -> subprocess.CompletedProcess[str]:
    (root / "scripts/gc/gc_repsel_matrix.sh").write_text(matrix)
    if metadata is not None:
        (root / SOURCE).write_text(metadata)
    env = {key: value for key, value in os.environ.items() if not key.startswith("PERRY_")}
    # The routing probes own a fake compiler under this temporary target.
    # A caller's Cargo target must never select the real compiler instead.
    env.update(CARGO_TARGET_DIR=str(root / "target"),
               PATH=str(root / "probes") + os.pathsep + env["PATH"],
               ROUTING_RECEIPTS=str(root / "receipts.jsonl"))
    receipts = root / "receipts.jsonl"
    receipts.unlink(missing_ok=True)
    return subprocess.run(
        ["bash", str(root / "scripts/gc/gc_repsel_matrix.sh"), "--no-build", "--arms", ARMS, "--filter", "/gc/",
         "--jobs", "1", "--defer-liveness", "--json", str(root / "report.json")],
        env=env, text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=30,
    )


def check_receipts(root: Path, result: subprocess.CompletedProcess[str]) -> None:
    assert result.returncode == 0, result.stdout[-2000:]
    report = json.loads((root / "report.json").read_text())
    receipts = [json.loads(line) for line in (root / "receipts.jsonl").read_text().splitlines()]
    runs = [receipt for receipt in receipts if receipt["stage"] == "run"]
    assert len(runs) == len(report["cells"]) == 4
    for cell, receipt in zip(report["cells"], runs):
        compile_env, run_env = assignments(cell["compile_env"]), assignments(cell["run_env"])
        assert compile_env == receipt["compile_env"], (cell["arm"], "compile receipt", receipt)
        assert run_env == receipt["run_env"], (cell["arm"], "run receipt", receipt)
        if cell["arm"] == "loop_polls":
            for effective in (compile_env, run_env):
                assert effective["PERRY_GC_SCHEDULE_SEED"] == "10061"
                assert effective["PERRY_GC_SCHEDULE_ALLOC_KB"] == "0"
                assert effective["PERRY_GC_PROTECT_FROMSPACE"] == "1"
                assert effective["PERRY_GC_VERIFY_EVACUATION"] == "1"
            assert compile_env["PERRY_GC_MOVING_LOOP_POLLS"] == "1"
            assert run_env["PERRY_GC_HEAP_LIMIT"] == "8"
        else:
            for effective in (compile_env, run_env):
                assert "PERRY_GC_SCHEDULE_SEED" not in effective, (cell["arm"], effective)
                assert "PERRY_GC_PROTECT_FROMSPACE" not in effective, (cell["arm"], effective)
        if cell["arm"] == "shipped_default":
            assert compile_env == {}
            assert run_env == {"PERRY_GC_TRACE": "1", "PERRY_GC_DIAG": "1"}
            assert cell["result"] == "PASS"
        else:
            assert cell["result"] == "UNVER", "command probes must never certify moving GC"
            # Every measured arm is compiled with the GC diagnostics, or it cannot report.
            assert compile_env["PERRY_GC_DIAG"] == "1", (cell["arm"], compile_env)
        if cell["arm"] == "wb_off":
            assert compile_env == {"PERRY_WRITE_BARRIERS": "0", "PERRY_GC_DIAG": "1"}
            assert run_env["PERRY_WRITE_BARRIERS"] == "0"


def self_test() -> None:
    for fixture, seed in [("language/object/gc/protected-poll-reclaim", "1"), ("language/object/gc/ic-leaf-json", "12435")]:
        result = subprocess.run(
            [sys.executable, "-B", str(ROOT / "scripts/gc/gc_matrix_fixture_env.py"),
             str(real_fixture(fixture))],
            capture_output=True, text=True, check=True,
        )
        settings = assignments(result.stdout)
        assert settings["PERRY_GC_SCHEDULE_SEED"] == seed
        assert settings["PERRY_GC_SCHEDULE_RATE"] == "1"
        assert settings["PERRY_GC_SCHEDULE_ALLOC_KB"] == "0"
        assert settings["PERRY_GC_PROTECT_FROMSPACE"] == "1"
        if fixture == "language/object/gc/ic-leaf-json":
            assert settings["PERRY_GC_VERIFY_EVACUATION"] == "1"
    if os.name == "nt":
        print("GC matrix routing self-test: needs Unix, the probes read RLIMIT_AS; skipped")
        return
    matrix = (ROOT / "scripts/gc/gc_repsel_matrix.sh").read_text()
    original_fixture = real_fixture(TEST).read_text()
    with tempfile.TemporaryDirectory(prefix="gc-matrix-routing-test-") as work:
        root = Path(work)
        for directory in ("scripts/gc", "scripts/test", "probes", "target/release"):
            (root / directory).mkdir(parents=True)
        (root / SOURCE).parent.mkdir(parents=True)
        # Each witness folder kind must list a case; the matrix filter drops this one.
        other = root / "tests/parity/language/string/representation/unused.ts"
        other.parent.mkdir(parents=True)
        other.write_text("")
        shutil.copy(ROOT / "scripts/gc/gc_matrix_fixture_env.py", root / "scripts/gc")
        shutil.copy(ROOT / "scripts/test/parity_fixture_limits.py", root / "scripts/test")
        shutil.copy(ROOT / "scripts/gc/gc_corpus_sources.py", root / "scripts/gc")
        shutil.copy(ROOT / "scripts/parity.py", root / "scripts")
        shutil.copy(ROOT / "scripts/test/parity_normalize.py", root / "scripts/test")
        shutil.copy(ROOT / ".node-version", root)
        (root / SOURCE).write_text(original_fixture)
        (root / "probes/node").write_text(
            "#!/usr/bin/env python3\nimport json, os, sys\nfrom pathlib import Path\n"
            "if '--version' not in sys.argv:\n"
            " source = next((arg for arg in reversed(sys.argv) if arg.endswith('.ts')), '')\n"
            " if not source or not Path(source).is_file(): raise SystemExit(3)\n"
            " with open(os.environ['ROUTING_RECEIPTS'], 'a') as f: "
            "f.write(json.dumps({'stage':'oracle','argv':sys.argv[1:], 'source':source})+'\\n')\n"
            "print('v' + Path('.node-version').read_text().strip() if '--version' in sys.argv else 'routing-probe-only')\n"
        )
        compiler = root / "target/release/perry"
        compiler.write_text(
            "#!/usr/bin/env python3\nimport json, os, sys\nfrom pathlib import Path\n"
            "captured = {k:v for k,v in os.environ.items() if k.startswith('PERRY_') and k != 'PERRY_BIN'}\n"
            "source = next((arg for arg in sys.argv if arg.endswith('.ts')), '')\n"
            "if not source or not Path(source).is_file(): raise SystemExit(3)\n"
            "receipt = {'stage':'compile', 'compile_env':captured, 'argv':sys.argv[1:], 'source':source}\n"
            "with open(os.environ['ROUTING_RECEIPTS'], 'a') as f: f.write(json.dumps(receipt)+'\\n')\n"
            "output = Path(sys.argv[sys.argv.index('-o')+1])\n"
            "runtime = '#!/usr/bin/env python3\\nimport json, os\\n'\n"
            "runtime += 'receipt = '+repr({'stage':'run','compile_env':captured})+'\\n'\n"
            "runtime += \"receipt['run_env'] = {k:v for k,v in os.environ.items() if k.startswith('PERRY_')}\\n\"\n"
            "runtime += \"import resource; receipt['limit_as'] = resource.getrlimit(resource.RLIMIT_AS)\\n\"\n"
            "runtime += \"with open(os.environ['ROUTING_RECEIPTS'], 'a') as f: f.write(json.dumps(receipt)+'\\\\n')\\n\"\n"
            "runtime += \"print('routing-probe-only')\\n\"\n"
            "output.write_text(runtime); output.chmod(0o755)\n"
        )
        compiler.chmod(0o755)
        (root / "probes/node").chmod(0o755)
        check_receipts(root, run_probe(root, matrix))
        receipts = [json.loads(line) for line in (root / "receipts.jsonl").read_text().splitlines()]
        assert [r["source"] for r in receipts if r["stage"] == "oracle"] == [SOURCE], receipts
        compiles = [r for r in receipts if r["stage"] == "compile"]
        assert compiles and all(r["source"] == SOURCE for r in compiles), compiles
        report = json.loads((root / "report.json").read_text())
        assert {c["test"] for c in report["cells"]} == {TEST}, report["cells"]
        # An empty witness folder kind fails before receipts or replacing a prior report.
        report_before = (root / "report.json").read_bytes()
        other.unlink()
        empty = run_probe(root, matrix)
        assert empty.returncode == 3 and "representation/" in empty.stdout, empty.stdout
        assert not (root / "receipts.jsonl").exists()
        assert (root / "report.json").read_bytes() == report_before
        other.write_text("")
        exposed = "// parity-node-argv: --expose-gc\n" + original_fixture
        check_receipts(root, run_probe(root, matrix, exposed))
        oracle = [json.loads(line) for line in (root / "receipts.jsonl").read_text().splitlines()
                  if json.loads(line)["stage"] == "oracle"]
        assert len(oracle) == 1 and "--expose-gc" in oracle[0]["argv"], oracle
        (root / SOURCE).write_text(original_fixture)
        mutations = {
            "missing compile-time instruments": (
                'effective_cenv="$effective_cenv ${FIXTURE_ENVS[$ti]}"', 'effective_cenv="$effective_cenv"'),
            "metadata leaks to OFF/control arms": (
                'if [ "$id" = loop_polls ] &&', 'if [ "$id" != absent ] &&'),
            "compile group aliases safepoint_minor": (
                'slug="${slug}_fixture"; fixture_group=1', 'fixture_group=1'),
        }
        for name, (old, new) in mutations.items():
            assert old in matrix
            result = run_probe(root, matrix.replace(old, new))
            try:
                check_receipts(root, result)
            except (AssertionError, KeyError):
                pass
            else:
                raise AssertionError(f"routing proof failed to reject sabotage: {name}")
        result = run_probe(root, matrix, "// parity-env: PERRY_NO_AUTO_OPTIMIZE=1\n" + original_fixture)
        assert result.returncode == 2, result.stdout
        assert not (root / "receipts.jsonl").exists(), "malformed metadata reached compiler"
        for name in ("node-suite/fetch/gc/fetch-streaming-chunks", "node-suite/worker_threads/gc/worker-transfer-ownership", "language/object/gc/ic-leaf-json", "language/object/gc/protected-poll-reclaim"):
            fixture = real_fixture(name)
            result = run_probe(root, matrix, fixture.read_text())
            report = json.loads((root / "report.json").read_text())
            receipts = [json.loads(line) for line in (root / "receipts.jsonl").read_text().splitlines()]
            oracle = next(r for r in receipts if r["stage"] == "oracle")
            assert ("--expose-gc" in oracle["argv"]) == (name in ("node-suite/fetch/gc/fetch-streaming-chunks", "node-suite/worker_threads/gc/worker-transfer-ownership"))
            expected = assignments(subprocess.check_output(
                [sys.executable, "-B", str(ROOT / "scripts/gc/gc_matrix_fixture_env.py"), str(fixture)], text=True))
            for cell in report["cells"]:
                for field in ("compile_env", "run_env"):
                    delivered = assignments(cell[field])
                    for key, value in expected.items():
                        if cell["arm"] == "loop_polls":
                            assert delivered[key] == value, (name, field, key)
                        else:
                            assert key not in delivered, (name, cell["arm"], key)
                if cell["arm"] == "loop_polls" and "exit=125" in cell["evidence"]:
                    assert name == "language/object/gc/protected-poll-reclaim" and cell["result"] == "FAIL"
                    assert not any(r["stage"] == "run" and
                                   r["compile_env"].get("PERRY_GC_SCHEDULE_SEED") == expected["PERRY_GC_SCHEDULE_SEED"]
                                   for r in receipts), "unsupported ceiling must not run witness"
                else:
                    assert cell["result"] == ("PASS" if cell["arm"] == "shipped_default" else "UNVER")
            if name == "language/object/gc/protected-poll-reclaim":
                for receipt in (r for r in receipts if r["stage"] == "run"):
                    if "PERRY_GC_SCHEDULE_SEED" in receipt["compile_env"]:
                        assert all(0 < limit <= 2147483648 for limit in receipt["limit_as"])
    print("GC matrix routing self-test: PASS (actual command env, 3 sabotage controls, early refusal; no GC acceptance)")


if __name__ == "__main__":
    self_test()
