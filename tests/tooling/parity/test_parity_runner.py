#!/usr/bin/env python3
"""Behaviour of `scripts/parity.py`, driven through its CLI and public helpers.

End-to-end cases run against a temporary repository with stand-in `node` and
`perry` executables (`tests/fixtures/parity_runner/`), so every verdict is
produced by the real compile/run/compare path, not by a mocked judge.
"""

import io
import json
import re
import os
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from pathlib import Path
from unittest import mock

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
FIXTURES = ROOT / "tests/fixtures/parity_runner"
sys.path.insert(0, str(ROOT / "scripts"))
sys.path.insert(0, str(ROOT / "scripts/test"))
sys.path.insert(0, str(ROOT / "scripts/wasi"))
sys.path.insert(0, str(ROOT / "scripts/ci"))
sys.path.insert(0, str(ROOT / "tests/tooling"))

import parity  # noqa: E402  (needs the sys.path entry above)
import parity_normalize  # noqa: E402
import wasi_run  # noqa: E402
import ci_plan  # noqa: E402
import test_owners  # noqa: E402
from fake_program import write_program, write_script  # noqa: E402

LIB_SUFFIX = ".lib" if os.name == "nt" else ".a"
LIB_PREFIX = "" if os.name == "nt" else "lib"


def make_repo(tmp: Path) -> Path:
    (tmp / "tests/fixtures/programs").mkdir(parents=True)
    (tmp / "tests/parity" / "node-suite").mkdir(parents=True)
    (tmp / ".node-version").write_text("1.0.0\n")
    runtime = tmp / "rt"
    runtime.mkdir()
    for stem in ("perry_runtime", "perry_stdlib"):
        (runtime / f"{LIB_PREFIX}{stem}{LIB_SUFFIX}").write_text("")
    (runtime / f"{LIB_PREFIX}perry_runtime{LIB_SUFFIX}.gc-effects").write_text("")
    return tmp.resolve()


def write(path: Path, text: str = "") -> Path:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8")
    return path


class Repo(unittest.TestCase):
    """A scratch repository plus the environment the runner reads."""

    def setUp(self):
        self.tmp = Path(parity.own_temp_dir("parity-runner-test-"))
        self.root = make_repo(self.tmp)
        env = {
            "PERRY_BIN": str(write_script(self.root / "bin/perry", FIXTURES / "fake_perry.py")),
            "PERRY_RUNTIME_DIR": str(self.root / "rt"),
            "NODE_BIN": str(write_script(self.root / "bin/node", FIXTURES / "fake_node.py")),
            "PERRY_HOST_PLATFORM": "linux",
        }
        patcher = mock.patch.dict(os.environ, env)
        patcher.start()
        self.addCleanup(patcher.stop)
        self.addCleanup(shutil.rmtree, self.tmp, True)

    def run_cli(self, *argv):
        report = self.root / "report.json"
        with mock.patch("sys.stdout"), mock.patch("sys.stderr"):
            code = parity.main(["run", "--mode", "fast", "--jobs", "2",
                                "--report", str(report), *argv], root=self.root)
        data = json.loads(report.read_text()) if report.exists() else None
        return code, data

    def statuses(self, data):
        return {entry["id"]: entry["status"] for entry in data["results"]}


class Discovery(unittest.TestCase):
    """Case ids are snapshot keys: they stay the ids the replaced shell runner reported."""

    def legacy_ids(self, suite):
        # The replaced runner's discovery and id derivation, without the cache
        # files that a run generates under node_modules/.cache.
        script = r'''
        cd "$1"
        if [ "$2" = all ]; then
          find tests/fixtures/programs -maxdepth 1 -type f \( -name '*.ts' -o -name '*.cts' -o -name '*.mts' -o -name 'test_*.cjs' \) \
            | while read -r f; do basename "$f" | sed -E 's/\.(m|c)?ts$//'; done
        else
          find tests/parity/node-suite -type f -name '*.ts' -not -path '*/fixtures/*' -not -path '*/node_modules/.cache/*' \
            | while read -r f; do r="${f#tests/parity/node-suite/}"; echo "node-suite/${r%.ts}"; done
        fi
        '''
        out = subprocess.run(["bash", "-c", script, "_", str(ROOT), suite],
                             capture_output=True, text=True, check=True).stdout
        return sorted(out.split())

    def test_test_files_ids_match_legacy(self):
        ids = [case_id for case_id, _ in parity.select(ROOT, ["test-files"])]
        self.assertTrue((ROOT / "tests/fixtures/programs").is_dir())
        self.assertEqual(sorted(ids), self.legacy_ids("all"))

    def test_node_suite_ts_ids_match_legacy(self):
        ids = [case_id for case_id, path in parity.select(ROOT, ["node-suite"])
               if path.suffix == ".ts"]
        self.assertGreater(len(ids), 1000)
        self.assertEqual(sorted(ids), self.legacy_ids("node-suite"))

    def test_selectors_subject_dir_and_file(self):
        with tempfile.TemporaryDirectory() as td:
            root = make_repo(Path(td))
            write(root / "tests/fixtures/programs/test_a.ts")
            write(root / "tests/fixtures/programs/test_b.cts")
            write(root / "tests/fixtures/programs/test_c.cjs")
            write(root / "tests/fixtures/programs/helper.cjs")
            write(root / "tests/fixtures/programs/sub/test_d.ts")
            write(root / "tests/parity/node-suite/fs/a.ts")
            write(root / "tests/parity/node-suite/fs/x/b.ts")
            write(root / "tests/parity/node-suite/fs/fixtures/dep.ts")
            write(root / "tests/parity/node-suite/path/a.ts")

            def ids(*selectors, **kw):
                return [i for i, _ in parity.select(root, list(selectors), **kw)]

            self.assertEqual(ids("test-files"), ["test_a", "test_b", "test_c.cjs"])
            self.assertEqual(ids("node-suite/fs"), ["node-suite/fs/a", "node-suite/fs/x/b"])
            self.assertEqual(ids(str(root / "tests/parity/node-suite/fs/x")), ["node-suite/fs/x/b"])
            self.assertEqual(ids(str(root / "tests/fixtures/programs/test_b.cts")), ["test_b"])
            self.assertEqual(len(ids(suite="all")), 6)
            self.assertEqual(ids(suite="node-suite", filters=["/a"]),
                             ["node-suite/fs/a", "node-suite/path/a"])
            with self.assertRaises(parity.HarnessError):
                ids("node-suite/nope")

    def test_sharding_is_round_robin_partition(self):
        full = [i for i, _ in parity.select(ROOT, ["node-suite/path"])]
        shards = [[i for i, _ in parity.select(ROOT, ["node-suite/path"], shard=(n, 3))]
                  for n in (1, 2, 3)]
        self.assertEqual(shards[0], full[0::3])
        self.assertEqual(shards[1], full[1::3])
        self.assertEqual(sorted(sum(shards, [])), sorted(full))

    def test_subject_roots_are_discovered_like_node_suite(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = make_repo(Path(tmp))
            write(root / "tests/parity/language/string/a.ts")
            write(root / "tests/parity/language/string/fixtures/dep.ts")
            write(root / "tests/parity/typescript/enum/x/b.ts")
            write(root / "tests/parity/perry/thread/c.ts")
            write(root / "tests/parity/npm/zod/d.ts")
            write(root / "tests/parity/expected/language/string/a.txt")

            def ids(*selectors, **kw):
                return [i for i, _ in parity.select(root, list(selectors), **kw)]

            self.assertEqual(ids("language/string"), ["language/string/a"])
            self.assertEqual(ids("typescript"), ["typescript/enum/x/b"])
            self.assertEqual(ids(str(root / "tests/parity/perry/thread/c.ts")), ["perry/thread/c"])
            self.assertEqual(ids(suite="all"), ["language/string/a", "npm/zod/d",
                                                "perry/thread/c", "typescript/enum/x/b"])
            self.assertEqual(parity.subject_of("typescript/enum/x/b"), "typescript/enum")

    def test_every_program_of_a_subject_is_a_case(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = make_repo(Path(tmp)).resolve()
            names = ["ts.ts", "cts.cts", "mts.mts", "js.js", "mjs.mjs", "cjs.cjs"]
            ids = ["ts", "cts", "mts", "js.js", "mjs.mjs", "cjs.cjs"]
            for subject_root in parity.SUBJECT_ROOTS:
                subject = root / "tests/parity" / subject_root / "formats"
                for name in names:
                    write(subject / name)
                    write(subject / "fixtures" / name)
                    write(subject / "node_modules/pkg" / name)
                write(subject / "types.json")
                selected = parity.select(root, [f"{subject_root}/formats"])
                self.assertEqual([cid for cid, _ in selected],
                                 sorted(f"{subject_root}/formats/{cid}" for cid in ids))
                for cid, path in selected:
                    self.assertEqual(parity.case_id(root, path), cid)

    def test_subject_of(self):
        self.assertEqual(parity.subject_of("test_gap_x"), "test-files")
        self.assertEqual(parity.subject_of("node-suite/fs/promises/a"), "node-suite/fs")

    def test_changed_expectations_and_snapshots_keep_subject_keys(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = make_repo(Path(temporary))
            case = "tests/parity/language/string/a.ts"
            write(root / case)
            write(root / "tests/fixtures/programs/test_legacy.ts")
            for expected in ("expected", "expected-exit"):
                with self.subTest(expected=expected):
                    self.assertEqual(test_owners.selectors(root, [
                        f"tests/parity/{expected}/language/string/a.txt"]), [case])
            snapshot = "tests/parity/snapshots/linux-fast/language/string.json"
            self.assertEqual(test_owners.selectors(root, [snapshot]), ["language/string"])
            self.assertEqual(test_owners.selectors(root, [
                "tests/parity/snapshots/linux-fast/test-files.json"]), [])


class GapLane(Repo):
    def test_the_lane_runs_the_folders_the_plan_names(self):
        workflow = (ROOT / ".github/workflows/test.yml").read_text()
        match = re.search(r'parity\.py (run "\$\{folders\[@\]\}" --mode fast [^\n]+)', workflow)
        self.assertIsNotNone(match)
        for subject_root in (*ci_plan.GAP_FOLDERS, "node-suite"):
            write(self.root / "tests/parity" / subject_root / "subject/any-name.ts")
        code, data = self.run_cli(*ci_plan.GAP_FOLDERS)
        self.assertEqual(code, 0)
        self.assertEqual(sorted(self.statuses(data)),
                         sorted(f"{r}/subject/any-name" for r in ci_plan.GAP_FOLDERS))

    def test_worker_subject_paths_are_trackable(self):
        shutil.copyfile(ROOT / ".gitignore", self.root / ".gitignore")
        env = {key: value for key, value in os.environ.items() if not key.startswith("GIT_")}
        env.update(GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull)
        subprocess.run(["git", "init", "--quiet", "--initial-branch=main"],
                       cwd=self.root, env=env, check=True, capture_output=True, timeout=10)
        paths = {
            "worker": True,
            "examples/worker/source.ts": True,
            "tests/parity/perry/worker/worker-not-compiled.ts": False,
            "tests/parity/expected/perry/worker/worker-not-compiled.txt": False,
            "tests/parity/perry/worker/worker": True,
        }
        for relative, ignored in paths.items():
            write(self.root / relative)
            with self.subTest(path=relative):
                result = subprocess.run(
                    ["git", "-c", f"core.excludesFile={os.devnull}",
                     "check-ignore", "--no-index", "--quiet", relative],
                    cwd=self.root, env=env, capture_output=True, timeout=10)
                self.assertEqual(result.returncode, 0 if ignored else 1, result.stderr)


class Headers(unittest.TestCase):
    def test_parses_every_header(self):
        text = (
            "// parity-argv: a  b\n"
            "  // parity-node-argv: --expose-gc --no-warnings\n"
            "// parity-env: A=1 B=two\n"
            "// parity-skip: needs a server\n"
            "// parity-argv: ignored second\n"
        )
        h = parity.parse_headers(text)
        self.assertEqual(h["argv"], ["a", "b"])
        self.assertEqual(h["node_argv"], ["--expose-gc", "--no-warnings"])
        self.assertEqual(h["env"], {"A": "1", "B": "two"})
        self.assertEqual(h["skip"], "needs a server")
        self.assertFalse(h["rlimit"])
        self.assertTrue(parity.parse_headers("// parity-rlimit-as-mb: 64\n")["rlimit"])
        self.assertIsNone(parity.parse_headers("x\n")["skip"])
        self.assertEqual(parity.parse_headers("// perry-test: run-timeout=60\n")["timeout"], 60)
        self.assertEqual(h["timeout"], parity.RUN_TIMEOUT)


class Expected(unittest.TestCase):
    def test_the_stress_header_names_the_shared_switches(self):
        env = parity.parse_headers("// parity-gc: stress\n// parity-env: A=1\n")["env"]
        self.assertEqual(env, {"PHEAP_STRESS": "everyalloc", "PHEAP_POISON": "1", "A": "1"})
        self.assertEqual(parity.parse_headers("// parity-gc: verify\n")["env"], {"PHEAP_VERIFY": "1"})
        with self.assertRaises(parity.HarnessError):
            parity.parse_headers("// parity-gc: stres\n")
        # The tests of the perry crate have the same two in Rust.
        rust = (parity.ROOT / "crates/perry/tests/support/gc_stress.rs").read_text(encoding="utf-8")
        for name, value in parity.gc_env("stress").items():
            self.assertIn(f'= ("{name}", "{value}");', rust)

    def test_the_poison_report_is_not_program_output(self):
        text = "a\n[poison] on: first quarantined page 0x1\n[poison] freed_cells=1 youngs=2\n[poison] FATAL: x\n"
        self.assertEqual(parity.normalize_unified_output(text), "a\n[poison] FATAL: x\n")
        text = "a\n[pheap-exit] verify=ok cells=1\n[noroots-exit] collections=2\n[pheap-verify] FATAL: x\n"
        self.assertEqual(parity.normalize_unified_output(text), "a\n[pheap-verify] FATAL: x\n")

    def test_looked_up_by_the_whole_case_id(self):
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            write(root / "tests/parity/expected/a.txt", "base")
            write(root / "tests/parity/expected/node-suite/m/a.txt", "byid")
            write(root / "tests/parity/expected-exit/node-suite/m/a.txt", " 3\n")
            path, code = parity.expected_for(root, "node-suite/m/a")
            self.assertEqual((path.read_text(), code), ("byid", 3))
            self.assertEqual(parity.expected_for(root, "node-suite/other/a"), (None, 0))


class Verdicts(Repo):
    def test_every_status(self):
        cases = {
            "test_pass": "// node-out: hi\n// perry-out: hi\n",
            "test_bool_folds": "// node-out: true\n// perry-out: 1\n",
            "test_mismatch": "// node-out: hi\n// perry-out: ho\n",
            "test_exit": "// node-out: hi\n// perry-out: hi\n// perry-exit: 3\n",
            "test_node_throw": "// node-out: boom\n// node-exit: 1\n// perry-out: boom\n// perry-exit: 1\n",
            "test_node_crash": "// node-signal\n",
            "test_crash": "// node-out: hi\n// perry-out: hi\n// perry-signal\n",
            "test_timeout": "// perry-sleep: 5\n",
            "test_skip": "// parity-skip: needs a server\n",
            "test_cfail": "// perry-compile-fail\n",
            "test_env": "// parity-env: PARITY_PROBE=probe\n// node-out: probe\n",
        }
        for name, text in cases.items():
            write(self.root / "tests/fixtures/programs" / f"{name}.ts", text)
        with mock.patch.object(parity, "RUN_TIMEOUT", 1):
            code, data = self.run_cli("--unpinned-oracle")
        self.assertEqual(code, 1)
        self.assertEqual(self.statuses(data), {
            "test_pass": "pass",
            "test_bool_folds": "pass",
            "test_mismatch": "parity_fail",
            "test_exit": "parity_fail",
            "test_node_throw": "pass",
            "test_node_crash": "node_fail",
            "test_crash": "crash",
            "test_timeout": "crash",
            "test_skip": "skipped",
            "test_cfail": "compile_fail",
            "test_env": "pass",
        })
        self.assertEqual(data["mode"], "fast")
        self.assertEqual(data["platform"], "linux")
        self.assertEqual(data["summary"]["crash_fail"], 2)
        self.assertEqual(sorted(data["failures"]["crash"]), ["test_crash", "test_timeout"])

    def test_a_failed_globals_script_retries_as_commonjs(self):
        write(self.root / "tests/parity/node-suite/globals/sloppy.ts",
              "// node-out: boom\n// node-exit: 1\n// perry-out: boom\n// perry-exit: 1\n")
        with mock.patch.object(parity, "compile_case", wraps=parity.compile_case) as compiled:
            _, data = self.run_cli("--unpinned-oracle", "node-suite/globals")
        self.assertEqual(self.statuses(data), {"node-suite/globals/sloppy": "pass"})
        self.assertIn("sloppy.cts", [call.args[5].name for call in compiled.call_args_list])

    def test_a_globals_script_on_which_node_runs_out_of_time_is_not_retried(self):
        write(self.root / "tests/parity/node-suite/globals/plain.ts", "// node-out: ok\n// perry-out: ok\n")
        sources, real = [], parity.run

        def run(cmd, timeout, cwd, env, out_path, job=False):
            if out_path.name != "node":
                return real(cmd, timeout, cwd, env, out_path, job)
            sources.append(Path(cmd[-1]).name)
            write(out_path)
            return 124 if len(sources) == 1 else 0

        with mock.patch.object(parity, "run", run):
            code, data = self.run_cli("--unpinned-oracle")
        self.assertEqual((code, self.statuses(data), sources),
                         (1, {"node-suite/globals/plain": "node_fail"}, ["plain.ts"]))

    def test_expected_output_replaces_node(self):
        write(self.root / "tests/fixtures/programs/test_x.ts", "// node-out: node\n// perry-out: perry\n// perry-exit: 2\n")
        write(self.root / "tests/parity/expected/test_x.txt", "perry\n")
        write(self.root / "tests/parity/expected-exit/test_x.txt", "2\n")
        code, data = self.run_cli()
        self.assertEqual(self.statuses(data), {"test_x": "pass"})
        self.assertEqual(code, 0)

    def test_zero_cases_is_harness_error(self):
        write(self.root / "tests/fixtures/programs/test_a.ts")
        code, _ = self.run_cli("--filter", "nothing-matches")
        self.assertEqual(code, 2)

    def test_missing_gc_sidecar_is_harness_error(self):
        write(self.root / "tests/fixtures/programs/test_a.ts")
        (self.root / f"rt/{LIB_PREFIX}perry_runtime{LIB_SUFFIX}.gc-effects").unlink()
        self.assertEqual(self.run_cli()[0], 2)

    def test_node_version_mismatch_refused_unless_overridden(self):
        write(self.root / "tests/fixtures/programs/test_a.ts")
        (self.root / ".node-version").write_text("9.9.9\n")
        code, _ = self.run_cli()
        self.assertEqual(code, 2)
        code, data = self.run_cli("--unpinned-oracle")
        self.assertEqual(code, 0)
        self.assertTrue(data["oracle_override"])

    def test_snapshot_gates_both_directions(self):
        write(self.root / "tests/fixtures/programs/test_a.ts", "// node-out: a\n// perry-out: b\n")
        write(self.root / "tests/fixtures/programs/test_b.ts")
        code, _ = self.run_cli()
        self.assertEqual(code, 1)  # test_a regressed: no snapshot means all pass
        code, _ = self.run_cli("--update")
        self.assertEqual(code, 0)
        snap = self.root / "tests/parity/snapshots/linux-fast/test-files.json"
        tests = json.loads(snap.read_text())["tests"]
        self.assertEqual(tests["test_a"]["status"], "parity_fail")
        self.assertIsNone(tests["test_a"]["issue"])
        self.assertEqual(tests["test_a"]["category"], "untriaged")
        self.assertEqual(self.run_cli()[0], 0)
        write(self.root / "tests/fixtures/programs/test_a.ts")  # fixed: the entry is now stale
        self.assertEqual(self.run_cli()[0], 1)
        self.assertEqual(self.run_cli("--update")[0], 0)
        self.assertNotIn("test_a", json.loads(snap.read_text())["tests"])

    def test_update_never_parks_a_crash(self):
        write(self.root / "tests/fixtures/programs/test_a.ts", "// perry-signal\n")
        code, _ = self.run_cli("--update")
        self.assertEqual(code, 1)
        snap = self.root / "tests/parity/snapshots/linux-fast/test-files.json"
        self.assertFalse(snap.exists() and "test_a" in json.loads(snap.read_text())["tests"])

    def test_parked_crash_in_snapshot_is_harness_error(self):
        write(self.root / "tests/fixtures/programs/test_a.ts")
        write(self.root / "tests/parity/snapshots/linux-fast/test-files.json",
              json.dumps({"tests": {"test_a": {"status": "crash"}}}))
        self.assertEqual(self.run_cli()[0], 2)


class CappedOutput(Repo):
    def test_only_the_prefix_is_kept_but_the_whole_output_is_counted(self):
        path = self.root / "output"
        with mock.patch.object(parity, "MAX_OUTPUT_LINES", 2), \
                mock.patch.object(Path, "read_bytes", side_effect=AssertionError("unbounded read")):
            for raw, expected in [
                (b"", ""), (b"\x00", ""), (b"a\r\n\xff\x00", "a\r\n\ufffd"),
                (b"a\n\n\0", "a\n"),
                (b"a\nb\nc\nd", "a\nb\nTRUNCATED at 2 lines (total: 4)"),
                (b"a\nb\nc\n", "a\nb\nTRUNCATED at 2 lines (total: 3)"),
            ]:
                path.write_bytes(raw)
                self.assertEqual(parity.read_capped(path), expected)

    def test_failed_native_compile_reads_its_diagnostics_once(self):
        write(self.root / "tests/fixtures/programs/a.ts", "// perry-compile-fail\n")
        with mock.patch.object(parity, "read_capped", wraps=parity.read_capped) as read:
            code, data = self.run_cli()
        self.assertEqual((code, self.statuses(data)), (1, {"a": "compile_fail"}))
        self.assertEqual(sum(call.args[0].name == "compile" for call in read.call_args_list), 1)

    def test_js_runtime_retry_reports_the_second_failure(self):
        source = write(self.root / "a.ts")
        ctx = {"root": self.root, "mode": "fast", "perry": "perry", "scratch": str(self.root),
               "times": {}}

        def fail(cmd, timeout, root, env, log):
            write(log, "second failure" if "--enable-js-runtime" in cmd else "perry-jsruntime")
            return 1

        with mock.patch.object(parity, "run", fail):
            _, status, detail = parity.compile_case(ctx, "a", source, "", parity.parse_headers(""),
                                                    source, [], self.root)
        self.assertEqual(status, "compile_fail")
        self.assertIn("second failure", detail)
        self.assertNotIn("perry-jsruntime", detail)


class RunTimeout(Repo):
    def test_a_case_that_asks_for_more_time_gets_it(self):
        programs = self.root / "tests/fixtures/programs"
        write(programs / "test_long.ts", "// perry-test: run-timeout=60\n// perry-sleep: 2\n")
        write(programs / "test_plain.ts", "// perry-sleep: 2\n")
        with mock.patch.object(parity, "RUN_TIMEOUT", 1):
            _, data = self.run_cli()
        self.assertEqual(self.statuses(data), {"test_long": "pass", "test_plain": "crash"})


class WebMode(Repo):
    def test_web_runtime_runs_the_generated_host_and_gates_without_a_baseline(self):
        # Adapt the replay fixtures at the executable boundary: unlike legacy
        # web, the compiler supplies the host and Node runs it directly.
        compiler = write_program(self.root / "compiler", f"""import subprocess, sys
from pathlib import Path
source, target, mode, output, directory = sys.argv[-5:]
if (target, mode, output) != ("--target", "web", "-o"):
    sys.exit(1)
page = Path(directory)
page.mkdir()
Path(source + ".output").write_text(str(page))
host = page / "perry-host.js"
subprocess.run([sys.executable, {str(FIXTURES / 'fake_perry.py')!r},
                source, "-o", host], check=True)
host.chmod(0o644)
""")
        node = write_program(self.root / "node", f"""import subprocess, sys
from pathlib import Path
stand_in = [] if Path(sys.argv[1]).name == "perry-host.js" else [{str(FIXTURES / 'fake_node.py')!r}]
sys.exit(subprocess.run([sys.executable, *stand_in, *sys.argv[1:]]).returncode)
""")
        cases = self.root / "tests/fixtures/programs"
        oracle = "// node-out: hi\n// node-exit: 7\n"
        write(cases / "test_pass.ts", oracle + "// perry-out: hi\n// perry-exit: 7\n")
        write(cases / "test_exit.ts", oracle + "// perry-out: hi\n")
        write(cases / "test_text.ts", oracle + "// perry-out: ho\n// perry-exit: 7\n")
        with mock.patch.dict(os.environ, PERRY_BIN=str(compiler), NODE_BIN=str(node)):
            code, data = self.run_cli("--mode", "web-runtime")
        self.assertEqual(code, 1)
        self.assertEqual(data["mode"], "web")  # `web-runtime` is an old spelling of the mode
        self.assertEqual(self.statuses(data), {
            "test_pass": "pass", "test_exit": "parity_fail", "test_text": "parity_fail",
        })
        outputs = {Path(p.read_text()) for p in cases.glob("*.output")}
        self.assertEqual(len(outputs), 3)
        self.assertFalse(any(page.exists() for page in outputs))
        self.assertFalse((self.root / "tests/parity/snapshots").exists())

    def test_web_legacy_mode_runs_the_page_and_gates_its_own_snapshot(self):
        write(self.root / "tests/fixtures/programs/test_pass.ts", "// node-out: hi\n// perry-out: hi\n")
        write(self.root / "tests/fixtures/programs/test_mismatch.ts", "// node-out: hi\n// perry-out: ho\n")
        shutil.rmtree(self.root / "rt")  # a web page links no native archive
        code, data = self.run_cli("--mode", "web-legacy", "--update")
        self.assertEqual(code, 0)
        self.assertEqual(data["mode"], "web-legacy")
        self.assertEqual(self.statuses(data), {"test_pass": "pass", "test_mismatch": "parity_fail"})
        snapshots = self.root / "tests/parity/snapshots"
        tests = json.loads((snapshots / "linux-web-legacy/test-files.json").read_text())["tests"]
        self.assertEqual(list(tests), ["test_mismatch"])
        self.assertFalse((snapshots / "linux-fast").exists())
        self.assertEqual(self.run_cli("--mode", "web-legacy")[0], 0)

    def test_accept_takes_a_web_report(self):
        report = self.root / "web.json"
        report.write_text(json.dumps({"platform": "linux", "mode": "web-legacy",
                                      "results": [{"id": "test_a", "status": "parity_fail"}]}))
        write(self.root / "tests/fixtures/programs/test_a.ts")
        with mock.patch("sys.stdout"), mock.patch("sys.stderr"):
            self.assertEqual(parity.main(["accept", str(report)], root=self.root), 0)
        snap = self.root / "tests/parity/snapshots/linux-web-legacy/test-files.json"
        self.assertEqual(json.loads(snap.read_text())["tests"]["test_a"]["status"], "parity_fail")


class Snapshots(unittest.TestCase):
    def test_diff_kinds(self):
        entries = {"b": {"status": "parity_fail"}, "c": {"status": "parity_fail"}}
        got = parity.diff({"a": "crash", "b": "pass", "c": "compile_fail", "d": "pass"}, entries)
        self.assertEqual(got, [("regression", "a", "pass", "crash"),
                               ("improvement", "b", "parity_fail", "pass"),
                               ("changed", "c", "parity_fail", "compile_fail")])

    def test_fold_keeps_provenance_and_unrun_entries(self):
        entries = {"b": {"status": "parity_fail", "issue": "42", "added": "2026-01-01",
                         "category": "bug-open", "reason": "why"},
                   "z": {"status": "skipped"}}
        folded, crashes = parity.fold({"b": "compile_fail", "c": "crash"}, entries,
                                      "2026-11-02", lambda _: True)
        self.assertEqual(folded["b"]["issue"], "42")
        self.assertEqual(folded["b"]["status"], "compile_fail")
        self.assertIn("z", folded)
        self.assertNotIn("c", folded)
        self.assertEqual(crashes, ["c"])

    def test_prune_resolves_every_case_extension(self):
        with tempfile.TemporaryDirectory() as td:
            root = make_repo(Path(td))
            write(root / "tests/fixtures/programs/test_c.cts")
            write(root / "tests/fixtures/programs/test_j.cjs")
            write(root / "tests/parity/node-suite/fs/a.ts")
            for case_id in ("test_c", "test_j.cjs", "node-suite/fs/a"):
                self.assertTrue(parity.case_exists(root, case_id), case_id)
            self.assertFalse(parity.case_exists(root, "test_gone"))
            entries = {i: {"status": "parity_fail"} for i in ("test_c", "test_j.cjs", "test_gone")}
            folded, _ = parity.fold({}, entries, "2026-11-02",
                                    lambda i: parity.case_exists(root, i))
            self.assertEqual(sorted(folded), ["test_c", "test_j.cjs"])


class Accept(Repo):
    def report(self, name, results, platform="linux"):
        path = self.root / name
        path.write_text(json.dumps({"platform": platform, "results": [
            {"id": i, "status": s} for i, s in results.items()]}))
        return str(path)

    def accept(self, *argv):
        with mock.patch("sys.stdout"), mock.patch("sys.stderr"):
            return parity.main(["accept", *argv], root=self.root)

    def test_accept_merges_reports_per_subject(self):
        write(self.root / "tests/fixtures/programs/test_a.ts")
        write(self.root / "tests/parity/node-suite/fs/x.ts")
        one = self.report("one.json", {"test_a": "parity_fail", "test_b": "pass"})
        two = self.report("two.json", {"node-suite/fs/x": "node_fail"})
        self.assertEqual(self.accept(one, two, "--mode", "auto"), 0)
        base = self.root / "tests/parity/snapshots/linux-auto"
        self.assertEqual(json.loads((base / "test-files.json").read_text())["tests"]["test_a"]["status"],
                         "parity_fail")
        self.assertEqual(json.loads((base / "node-suite/fs.json").read_text())["tests"]
                         ["node-suite/fs/x"]["status"], "node_fail")

    def test_accept_keeps_a_subject_cjs_case(self):
        write(self.root / "tests/parity/node-suite/fs/x.ts")
        write(self.root / "tests/parity/node-suite/fs/test_y.cjs")
        write(self.root / "tests/parity/node-suite/fs/z.mts")
        one = self.report("one.json", {"node-suite/fs/x": "parity_fail",
                                       "node-suite/fs/test_y.cjs": "parity_fail",
                                       "node-suite/fs/z": "parity_fail"})
        self.assertEqual(self.accept(one, "--mode", "fast"), 0)
        tests = json.loads((self.root / "tests/parity/snapshots/linux-fast/node-suite/fs.json")
                           .read_text())["tests"]
        self.assertEqual(sorted(tests), ["node-suite/fs/test_y.cjs", "node-suite/fs/x", "node-suite/fs/z"])

    def test_accept_drops_a_case_whose_only_match_is_not_runnable(self):
        write(self.root / "tests/parity/node-suite/fs/gone")
        one = self.report("one.json", {"node-suite/fs/gone": "parity_fail"})
        self.assertEqual(self.accept(one, "--mode", "fast"), 0)
        path = self.root / "tests/parity/snapshots/linux-fast/node-suite/fs.json"
        self.assertNotIn("node-suite/fs/gone", json.loads(path.read_text())["tests"] if path.exists() else {})

    def test_accept_rejects_conflicting_duplicates(self):
        one = self.report("one.json", {"test_a": "parity_fail"})
        two = self.report("two.json", {"test_a": "pass"})
        self.assertEqual(self.accept(one, two, "--mode", "fast"), 2)
        self.assertFalse((self.root / "tests/parity/snapshots").exists())


class WasiGapSamples(unittest.TestCase):
    def test_every_sample_is_a_case(self):
        for name in wasi_run.GAP_SAMPLES:
            self.assertTrue((ROOT / "tests/parity" / f"{name}.ts").is_file(), name)

    def test_smoke_and_acceptance_locators_reach_compiler_preflight(self):
        compiler = (ROOT / "missing-compiler").resolve()
        for suite, flavour in (("smoke", "p2"), ("acceptance", "p2"), ("acceptance", "p1")):
            with self.subTest(suite=suite, flavour=flavour):
                result = subprocess.run([
                    sys.executable, str(ROOT / "scripts/wasi/wasi_run.py"), str(compiler),
                    "--suite", suite, "--flavour", flavour,
                ], capture_output=True, text=True, timeout=10)
                self.assertEqual(result.returncode, 2)
                self.assertEqual(result.stdout, "")
                self.assertIn(f"compiler not found: {compiler}", result.stderr)


class GcWitnesses(Repo):
    def source_cli(self, *args):
        return subprocess.run(
            [sys.executable, str(ROOT / "scripts/gc/gc_corpus_sources.py"),
             "--root", str(self.root), *args], capture_output=True, text=True, timeout=10)

    def test_the_folder_registers_a_witness(self):
        write(self.root / "tests/parity/language/object/gc/b.ts")
        write(self.root / "tests/parity/language/object/plain.ts")
        write(self.root / "tests/parity/language/object/gc/fixtures/helper.ts")
        write(self.root / "tests/parity/node-suite/util/inspect/gc/a.ts")
        write(self.root / "tests/parity/language/array/representation/c.ts")
        gc = ["language/object/gc/b\ttests/parity/language/object/gc/b.ts",
              "node-suite/util/inspect/gc/a\ttests/parity/node-suite/util/inspect/gc/a.ts"]
        rep = ["language/array/representation/c\ttests/parity/language/array/representation/c.ts"]
        self.assertEqual(self.source_cli("--folder", "gc").stdout.splitlines(), gc)
        self.assertEqual(self.source_cli().stdout.splitlines(), rep + gc)

    def test_an_empty_folder_kind_is_an_error(self):
        write(self.root / "tests/parity/language/object/gc/b.ts")
        result = self.source_cli()
        self.assertEqual((result.returncode, result.stdout), (3, ""))
        self.assertIn("representation/", result.stderr)


class ArchivePreflight(Repo):
    def test_a_missing_archive_is_named(self):
        archive = f"{LIB_PREFIX}perry_stdlib{LIB_SUFFIX}"
        (self.root / "rt" / archive).unlink()
        path = write(self.root / "tests/parity/test_gap_x.ts", 'import * as http from "node:http";\n')
        with self.assertRaises(parity.HarnessError) as error:
            parity.check_toolchain(self.root, "fast", [("test_gap_x", path)])
        self.assertIn(archive, str(error.exception))
        self.assertIn("-p perry-stdlib-static", str(error.exception))

    def test_every_subject_needs_only_the_runtime_and_stdlib_archives(self):
        for cid, relative in [
                ("node-suite/http/test_regular", "tests/parity/node-suite/http/test_regular.ts"),
                ("test_regular", "tests/fixtures/programs/test_regular.ts"),
                ("language/object/test_regular", "tests/parity/language/object/test_regular.ts"),
                ("node-suite/crypto/test_regular", "tests/parity/node-suite/crypto/test_regular.ts")]:
            path = write(self.root / relative)
            with self.subTest(case_id=cid):
                _, runtime = parity.check_toolchain(self.root, "fast", [(cid, path)])
                self.assertEqual(runtime, self.root / "rt")


class Lanes(unittest.TestCase):
    def test_port_and_timing_cases_run_serially(self):
        self.assertTrue(parity.runs_serially("node-suite/timers/a", ""))
        self.assertTrue(parity.runs_serially("test_gap_x", 'import net from "node:net";'))
        self.assertFalse(parity.runs_serially("test_gap_x", "console.log(1);"))
        # Streams bind no port and spawn nothing; their verdicts hold under load.
        stream = 'import { Readable } from "node:stream";'
        self.assertFalse(parity.runs_serially("node-suite/stream/a", stream))
        self.assertFalse(parity.runs_serially("node-suite/console/a", stream))
        # Instrumentation modules bind no port either; async_hooks follows
        # fs.watch, whose timeout a loaded machine trips, so it stays serial.
        for module in ("perf_hooks", "diagnostics_channel", "v8", "trace_events"):
            self.assertFalse(parity.runs_serially(f"node-suite/{module}/a", ""), module)
        self.assertTrue(parity.runs_serially("node-suite/async_hooks/a", ""))

    def test_only_a_module_that_binds_a_port_is_serial(self):
        self.assertTrue(parity.runs_serially("test_gap_x", 'import { WebSocketServer } from "ws";'))
        self.assertFalse(parity.runs_serially("test_gap_x", 'import zlib from "node:zlib";'))

    def test_only_auto_mode_rebuilds_a_runtime(self):
        plain = parity.parse_headers("")
        pinned = parity.parse_headers("// parity-env: PERRY_NO_AUTO_OPTIMIZE=1\n")
        self.assertTrue(parity.auto_optimizes(plain, "auto"))
        self.assertFalse(parity.auto_optimizes(pinned, "auto"))
        for mode in ("fast", "web", "web-legacy"):
            self.assertFalse(parity.auto_optimizes(plain, mode), mode)


class AutoWarmup(Repo):
    def test_warmups_are_real_cases_including_serial_cases(self):
        root = self.root / "tests/parity"
        write(root / "language/a/skip.ts", "// parity-skip: unsupported\n")
        write(root / "language/a/x.ts", "// parity-env: A=1\n")
        write(root / "language/a/y.ts")
        write(root / "node-suite/http/a.cjs")
        write(root / "node-suite/http/b.ts")
        write(root / "language/b/pinned.ts", "// parity-env: PERRY_NO_AUTO_OPTIMIZE=1\n")
        with mock.patch.object(parity, "run", wraps=parity.run) as run:
            code, data = self.run_cli("--mode", "auto", "--update")
        self.assertEqual(code, 0)
        self.assertEqual(data["summary"]["parity_pass"], 5)
        self.assertEqual(self.statuses(data)["language/a/skip"], "skipped")
        calls = [c.args for c in run.call_args_list if c.args[0][0] == os.environ["PERRY_BIN"]]
        self.assertEqual([Path(c[0][-3]).name for c in calls[:2]], ["x.ts", "a.cjs"])
        self.assertEqual(calls[0][3]["A"], "1")
        self.assertEqual(calls[1][0][1], "compile")
        self.assertCountEqual([Path(c[0][-3]).name for c in calls],
                              ["x.ts", "y.ts", "a.cjs", "b.ts", "pinned.ts"])

    def test_serial_warmup_compile_failure_is_retried_and_reported(self):
        write(self.root / "tests/parity/node-suite/http/a.ts", "// perry-compile-fail\n")
        with mock.patch.object(parity, "run", wraps=parity.run) as run:
            code, data = self.run_cli("--mode", "auto")
        self.assertEqual((code, self.statuses(data)), (1, {"node-suite/http/a": "compile_fail"}))
        self.assertEqual(sum(c.args[0][0] == os.environ["PERRY_BIN"] for c in run.call_args_list), 2)


class SerialLane(Repo):
    def case(self, name, *directives):
        return write(self.root / "tests/fixtures/programs" / f"{name}.ts",
                     'import "node:timers";\n' + "".join(f"// {d}\n" for d in directives))

    def logged_run(self, *argv, disturbed=()):
        """Run the CLI; `disturbed` cases fail whenever they share the machine."""
        runs, compiles, real_run, real_compile = [], [], parity.run_case, parity.compile_case

        def run_case(ctx, cid, path, built=None, keep=False):
            runs.append((cid, "shared" if keep else "alone"))
            verdict = real_run(ctx, cid, path, built, keep)
            return ("parity_fail", "neighbour") if keep and cid in disturbed else verdict

        def compile_case(ctx, cid, *rest):
            compiles.append(cid)
            return real_compile(ctx, cid, *rest)

        with mock.patch.object(parity, "run_case", run_case), \
                mock.patch.object(parity, "compile_case", compile_case):
            code, data = self.run_cli("--unpinned-oracle", *argv)
        return code, self.statuses(data), runs, compiles

    def test_a_disturbed_case_is_judged_by_its_run_alone(self):
        for name in ("test_a", "test_b", "test_c"):
            self.case(name, "node-out: hi", "perry-out: hi")
        code, statuses, runs, compiles = self.logged_run(disturbed=("test_a",))
        self.assertEqual((code, set(statuses.values())), (0, {"pass"}))
        self.assertEqual(sorted(runs[:3]), [(c, "shared") for c in ("test_a", "test_b", "test_c")])
        self.assertEqual(runs[3:], [("test_a", "alone")])
        self.assertEqual(sorted(compiles), ["test_a", "test_b", "test_c"])  # The build is reused.

    def test_only_the_verdict_the_snapshot_expects_stands_without_a_run_alone(self):
        for name in ("test_known", "test_fixed"):
            self.case(name, "node-out: a", "perry-out: b")
        self.assertEqual(self.run_cli("--unpinned-oracle", "--update")[0], 0)
        self.case("test_fixed", "node-out: a", "perry-out: a")
        self.case("test_new", "node-out: a", "perry-out: b")
        code, statuses, runs, _ = self.logged_run()
        self.assertEqual(code, 1)
        self.assertEqual(statuses, {"test_known": "parity_fail", "test_fixed": "pass",
                                    "test_new": "parity_fail"})
        self.assertEqual(sorted(cid for cid, lane in runs if lane == "alone"),
                         ["test_fixed", "test_new"])

    def test_a_case_that_node_fails_is_not_repeated(self):
        self.case("test_a", "node-signal")
        code, statuses, runs, _ = self.logged_run()
        self.assertEqual((code, statuses, runs), (1, {"test_a": "node_fail"}, [("test_a", "shared")]))

    def test_second_runs_share_a_quiet_machine_and_only_an_unsteady_failure_runs_with_nothing_beside(self):
        names = ["test_fixed", "test_moody", "test_red", "test_wild"]
        # The second run of each case, by the verdicts of its runs beside others.
        verdicts = {"test_fixed": ["parity_fail x", "pass "], "test_moody": ["parity_fail x", "parity_fail y"],
                    "test_red": ["parity_fail x"] * 2, "test_wild": ["crash x", "parity_fail x"]}
        for name in names:
            self.case(name, "node-out: hi", "perry-out: hi")
        lock, live, most, runs, compiles, real = threading.Lock(), [], [0, 0], [], [], parity.compile_case

        def run_case(ctx, cid, path, built=None, keep=False):
            with lock:
                live.append(cid)
                runs.append((cid, keep))
                second = [c for c, _ in runs].count(cid) > 1
                most[second] = max(most[second], len(live))
            time.sleep(0.1)
            with lock:
                if not keep:
                    self.assertEqual(live, [cid])
                live.remove(cid)
            return tuple(verdicts[cid].pop(0).split(" ")) if verdicts[cid] else ("pass", "")

        def compile_case(ctx, cid, *rest):
            compiles.append(cid)
            return real(ctx, cid, *rest)

        with mock.patch.object(parity, "run_case", run_case), \
                mock.patch.object(parity, "compile_case", compile_case):
            code, data = self.run_cli("--unpinned-oracle", "--jobs", "6")
        self.assertEqual((code, self.statuses(data)), (1, {**dict.fromkeys(names, "pass"), "test_red": "parity_fail"}))
        self.assertEqual(sorted(cid for cid, keep in runs if not keep), ["test_moody", "test_wild"])
        self.assertEqual((most[True], sorted(compiles)), (2, names))

    def test_the_summary_tells_a_disturbed_case_from_an_improvement(self):
        self.case("test_fixed", "node-out: a", "perry-out: b")
        self.assertEqual(self.run_cli("--unpinned-oracle", "--update")[0], 0)
        for name in ("test_fixed", "test_disturbed"):
            self.case(name, "node-out: a", "perry-out: a")
        with mock.patch.object(parity, "print", create=True) as printed:
            self.logged_run(disturbed=("test_disturbed",))
        summary = next(c.args[0] for c in printed.call_args_list if "ran again alone" in c.args[0])
        self.assertIn("2 cases ran again alone, 1 of them passed only then", summary)
        self.assertIn("- test_disturbed: parity_fail beside other cases (neighbour)", summary)
        self.assertNotIn("test_fixed", summary)

    def test_builds_beyond_the_bound_compile_again_before_any_case_runs_alone(self):
        names = [f"test_{n}" for n in range(6)]
        for name in names:
            self.case(name, "node-out: hi", "perry-out: hi")
        for bound, again in ((parity.HELD_BUILDS, 0), (4, 2)):
            with self.subTest(bound), mock.patch.object(parity, "HELD_BUILDS", bound):
                code, statuses, runs, compiles = self.logged_run("--jobs", "1", disturbed=names)
                self.assertEqual((code, set(statuses.values())), (0, {"pass"}))
                self.assertEqual(sorted(runs[6:]), [(name, "alone") for name in names])
                self.assertEqual(len(compiles), 6 + again)

    def test_held_builds_and_new_ones_share_one_batch(self):
        names = [f"test_{n}" for n in range(6)]
        for name in names:
            self.case(name, "node-out: hi", "perry-out: hi")
        scratch, most, real = self.tmp / "scratch", 0, parity.wait
        scratch.mkdir()
        failed, compile_case = [], parity.compile_case

        def counted(futures, **kwargs):
            nonlocal most
            done = real(futures, **kwargs)
            most = max(most, len(list(scratch.glob("*/*/case*"))))
            return done

        # The first two leave no build at first, so the other four are held.
        def first_fails(ctx, cid, *rest):
            if cid in names[:2] and cid not in failed:
                failed.append(cid)
                return None, "compile_fail", ""
            return compile_case(ctx, cid, *rest)

        with mock.patch.object(parity, "wait", counted), \
                mock.patch.object(parity, "compile_case", first_fails), \
                mock.patch.object(parity, "HELD_BUILDS", 4), \
                mock.patch.object(parity.tempfile, "tempdir", str(scratch)):
            code, _, _, _ = self.logged_run("--jobs", "1", disturbed=names)
        self.assertEqual((code, most), (0, 4))

    def test_cases_that_name_one_port_never_run_together(self):
        for lane, module in (("shared", 'import "node:timers";'), ("parallel", "")):
            with self.subTest(lane):
                self.assert_ports_apart(module)

    def test_a_compile_does_not_hold_the_port(self):
        for name, module in (("test_a", 'import "node:timers";'), ("test_b", "")):
            write(self.root / "tests/fixtures/programs" / f"{name}.ts", f"{module}\nlisten(18993);\n")
        locks, held, real_lock, real = [], [], threading.Lock, parity.compile_case

        def lock():
            locks.append(real_lock())
            return locks[-1]

        def compile_case(ctx, cid, *rest):
            held.append((cid, any(made.locked() for made in locks)))
            return real(ctx, cid, *rest)

        with mock.patch.object(parity, "compile_case", compile_case), \
                mock.patch.object(parity, "threading", mock.Mock(Lock=lock)):
            code, _ = self.run_cli("--unpinned-oracle", "--jobs", "1")
        self.assertEqual(code, 0)
        self.assertTrue(locks)
        self.assertEqual(sorted(held), [("test_a", False), ("test_b", False)])

    def test_fixed_ports_of_a_case(self):
        for text, ports in (('const port = parseInt(process.argv[2] || "18099", 10);', ["18099"]),
                            ("const wsPort: number = Number(env.P ?? 18952);", ["18952"]),
                            ("listen({ port: 18994, backlog: 5110 })", ["18994"]),
                            ("connect(18993); connect(18992)", ["18992", "18993"]),
                            ("server.listen(0); let port = 0, size = 65536;", []),
                            ("net.connect(17891)", ["17891"])):
            with self.subTest(text):
                self.assertEqual(sorted(parity.FIXED_PORT.findall(text)), ports)

    def assert_ports_apart(self, module):
        for name, line in (("test_a", "const PORT = 18993;"), ("test_b", "server.listen(18993);"),
                           ("test_c", 'fetch("http://127.0.0.1:18993/");'), ("test_d", "listen({ port: 18994 });"),
                           ("test_e", "const port: number = 18994, other = { port: 18993 };"),
                           ("test_f", "server.listen(18995);")):
            write(self.root / "tests/fixtures/programs" / f"{name}.ts", f"{module}\n{line}\n")
        # Even if test_e takes both ports first, test_f can run beside it.
        overlap = threading.Event()
        lock, live, clashes, real = threading.Lock(), [], [], parity.run_case

        def run_case(ctx, cid, path, *rest, **kwargs):
            ports = set(re.findall(r"1899\d", path.read_text()))
            with lock:
                clashes.extend((cid, other) for other, used in live if used & ports)
                live.append((cid, ports))
                if len(live) > 1:
                    overlap.set()
            try:
                self.assertTrue(overlap.wait(10), "independent ports did not run concurrently")
                return real(ctx, cid, path, *rest, **kwargs)
            finally:
                with lock:
                    live.remove((cid, ports))

        with mock.patch.object(parity, "run_case", run_case):
            code, data = self.run_cli("--unpinned-oracle", "--jobs", "6")
        self.assertEqual((code, len(self.statuses(data)), clashes), (0, 6, []))

    def test_a_failed_compile_is_repeated(self):
        self.case("test_a", "perry-compile-fail")
        code, statuses, _, compiles = self.logged_run()
        self.assertEqual((code, statuses["test_a"], len(compiles)), (1, "compile_fail", 2))

    def test_packages_compiled_from_source_start_each_lane(self):
        for cid in ("language/a/test_a", "npm/b/test_b"):
            write(self.root / "tests/parity" / f"{cid}.ts",
                  'import "node:timers";\n// node-out: hi\n// perry-out: hi\n')
        ran, real = [], parity.run_case

        def logged(ctx, cid, *rest, **kwargs):
            ran.append(cid)
            return real(ctx, cid, *rest, **kwargs)

        with mock.patch.object(parity, "run_case", logged):
            code, _ = self.run_cli("--unpinned-oracle", "--jobs", "1")
        self.assertEqual(code, 0)
        self.assertEqual(ran, ["npm/b/test_b", "language/a/test_a"])

    def test_a_failed_harness_step_leaves_no_work_directory(self):
        for name in ("test_a", "test_b", "test_c"):
            write(self.root / "tests/fixtures/programs" / f"{name}.ts",
                  'import "node:timers";\n// node-out: hi\n// perry-out: hi\n')
        scratch, real = self.tmp / "scratch", parity.compile_case
        scratch.mkdir()

        def failing(ctx, cid, *args):
            if cid == "test_b":
                raise parity.HarnessError("compiler vanished")
            return real(ctx, cid, *args)

        with mock.patch.object(parity, "compile_case", failing), \
                mock.patch.object(parity.tempfile, "tempdir", str(scratch)):
            code, _ = self.run_cli("--unpinned-oracle")
        self.assertEqual(code, 2)
        self.assertEqual(list(scratch.iterdir()), [])

    def test_an_interrupted_run_leaves_no_work_directory(self):
        for name in ("test_a", "test_b"):
            write(self.root / "tests/fixtures/programs" / f"{name}.ts",
                  'import "node:timers";\n// node-out: hi\n// perry-out: hi\n')
        scratch, real = self.tmp / "scratch", parity.wait
        scratch.mkdir()

        def interrupted(futures, **_):
            real(futures)
            # Both finished cases still hold a build at this point.
            self.assertEqual(len(list(scratch.glob("*/*/case*"))), 2)
            raise KeyboardInterrupt

        with mock.patch.object(parity, "wait", interrupted), \
                mock.patch.object(parity.tempfile, "tempdir", str(scratch)), \
                self.assertRaises(KeyboardInterrupt):
            self.run_cli("--unpinned-oracle")
        self.assertEqual(list(scratch.iterdir()), [])


class TemporaryFiles(Repo):
    # Text only, or a call that throws before it writes.
    FIXED_TMP = {
        "fs-promises/arg-validation.ts", "fs/callbacks/arg-validation.ts",
        "fs/callbacks/callback-error-propagation.ts", "fs/fs-read-stream-error-order.ts",
        "fs/stats/statfs-sync-invalid.ts", "fs/sync/arg-validation-details.ts",
        "zlib/node-argvalidation.ts",
    }

    def test_no_case_writes_to_a_fixed_path_in_tmp(self):
        fixed = re.compile(
            r"""^[^\n]*?(?:\b(?:const|let|var)\s+\w+(?:\s*:\s*\w+)?\s*=\s*"""
            r"""|\b(?:appendFile|copyFile|cp|createWriteStream|link|mkdir|mkdtemp|open|rename|symlink|"""
            r"""writeFile)(?:Sync)?\(\s*)["'`]/tmp/""", re.M)
        parity_cases = ROOT / "tests/parity"
        found = {path.relative_to(parity_cases).as_posix().removeprefix("node-suite/")
                 for path in parity_cases.rglob("*")
                 if path.suffix in (".ts", ".mts", ".cts", ".js", ".mjs", ".cjs") and path.is_file()
                 and not {"node_modules", "output"} & set(path.relative_to(parity_cases).parts)
                 and fixed.search(path.read_text(encoding="utf-8", errors="replace"))}
        self.assertEqual(found, self.FIXED_TMP, "write below os.tmpdir(), in a folder of mkdtempSync")

    def test_node_and_perry_get_one_empty_folder_of_the_run(self):
        for name in ("test_a", "test_b"):
            write(self.root / "tests/fixtures/programs" / f"{name}.ts", "")
        scratch, real, seen = self.tmp / "scratch", parity.run, []
        scratch.mkdir()

        def leaving(cmd, timeout, cwd, env, out_path, job=False):
            if job:
                folder = Path(env["TMPDIR"])
                self.assertEqual({env["TEMP"], env["TMP"]}, {str(folder)})
                self.assertEqual(list(folder.iterdir()), [])
                self.assertIn(scratch, folder.parents)
                write(folder / "left/behind")
                seen.append(folder)
            return real(cmd, timeout, cwd, env, out_path, job)

        with mock.patch.object(parity, "run", leaving), \
                mock.patch.object(parity.tempfile, "tempdir", str(scratch)):
            code, _ = self.run_cli("--unpinned-oracle")
        self.assertEqual(code, 0)
        self.assertEqual(sorted(seen.count(folder) for folder in set(seen)), [2, 2])
        self.assertEqual(list(scratch.iterdir()), [])

    def test_a_child_that_outlives_its_program_is_ended(self):
        beat = self.tmp / "beat"
        child = f"import time\nwhile True: open({str(beat)!r}, 'a').write('.'); time.sleep(0.05)"
        program = (f"import os, subprocess, sys, time\nsubprocess.Popen([sys.executable, '-c', {child!r}])\n"
                   f"while not os.path.exists({str(beat)!r}): time.sleep(0.05)")
        code = parity.run([sys.executable, "-c", program], 30, self.tmp, dict(os.environ),
                          self.tmp / "out", job=True)
        self.assertEqual(code, 0)
        time.sleep(0.3)
        size = beat.stat().st_size
        time.sleep(0.5)
        self.assertEqual(beat.stat().st_size, size)

    def test_the_folder_of_a_killed_run_goes_with_the_next_run(self):
        ended = subprocess.Popen([sys.executable, "-c", ""])
        ended.wait()
        with mock.patch.object(parity.tempfile, "tempdir", str(self.tmp)):
            killed, live, other = (write(self.tmp / name / "file").parent for name in (
                f"perry-parity-{ended.pid}-a", f"perry-parity-{os.getppid()}-a", "perry-parity-fzs4-2rz"))
            with parity.scratch_dir() as scratch:
                self.assertIn(f"perry-parity-{os.getpid()}-", scratch)
                self.assertEqual([path.exists() for path in (killed, live, other)], [False, True, True])

    def test_a_folder_that_stays_is_named(self):
        with mock.patch.object(parity.shutil, "rmtree"), mock.patch("sys.stderr", io.StringIO()) as err:
            parity.remove_tree(str(self.tmp), patience=0)
        self.assertIn(str(self.tmp), err.getvalue())


class Joined(Repo):
    def case(self, cid, text="", ext=".ts"):
        return write(self.root / "tests/parity" / (cid + ext), text)

    def joined_run(self, *argv):
        """The CLI run, what it printed, and the cases of each compile."""
        compiles, real = [], parity.compile_case

        def compile_case(ctx, cid, path, *rest):
            entry = path.read_text(encoding="utf-8")
            compiles.append(sorted(re.findall(r'import\(".*/([^/]+)\.ts"\)', entry)) or [cid.split("/")[-1]])
            return real(ctx, cid, path, *rest)

        with mock.patch.object(parity, "compile_case", compile_case), \
                mock.patch.object(parity, "print", create=True) as printed:
            code, data = self.run_cli("--unpinned-oracle", *argv)
        text = "\n".join(str(c.args[0]) for c in printed.call_args_list if c.args)
        return code, self.statuses(data), sorted(compiles), text

    def test_the_rule_of_what_needs_its_own_program(self):
        own = [
            'const fs = require("node:fs");', "module.exports = 1;", "console.log(__dirname);",
            "console.log(import.meta.main);", "fork(process.execPath);",
            'new Worker("./w.js");', "console.log(process.argv);", 'process.on("uncaughtException", f);', 'eval("1");',
            'new Function("return 1");', 'import("./other.ts");', "server.listen(18993);",
            "// parity-env: A=1", "// parity-argv: x", "// parity-compile-argv: --x", "// parity-skip: why",
            "Array.prototype.map = f;", "(Array.prototype as any)[1] = 2;", "Object.prototype[key] = 1;",
            'Object.defineProperty(Array.prototype, "x", {});', 'Object.defineProperty(globalThis, "x", {});',
            "Object.setPrototypeOf(Map.prototype, null);", "delete (globalThis as any).fetch;",
            "delete Object.prototype.x;", "(globalThis as any).fetch = f;", 'globalThis["x"] = 1;',
            "Math.random = () => 1;", "console.log = f;", "syncBuiltinESMExports();", "Math.x += 1;",
            # Written to through another name.
            "patch(Uint8Array.prototype);", "const p = Map.prototype;", "const g = globalThis as any;",
            "const m: any = Math;", "Object.getPrototypeOf([]).x = 1;", "[].__proto__.x = 1;",
        ]
        shared = [
            'import fs from "node:fs";', 'import { fork } from "node:child_process";', 'import cluster from "node:cluster";',
            'import { isMainThread } from "node:worker_threads";', "process.stdin.resume();", "const o = Object.assign({}, a);", "if (a.prototype.b === c) d();",
            "// Array.prototype.map = f; with require() in a comment", "process.exitCode = 1;", "read(new URL('./a', import.meta.url));",
            "const same = JSON.stringify(a) === b;", "this.console.x = 1;", "Array.prototype.map.call(a, f);",
            "if (globalThis.fetch === f) g();", "console.log((globalThis as any).x);", "const s = String(1);", "class A { x = 1 }",
        ]
        for i, text in enumerate(own + shared):
            with self.subTest(text):
                kind = parity.joined_with(self.root, "node-suite/x/c", self.case(f"node-suite/x/{i}", text))
                self.assertEqual(kind, None if text in own else ("node-suite", False))
        for ext in (".cts", ".cjs", ".js", ".mjs"):
            self.assertIsNone(parity.joined_with(self.root, "node-suite/x/c", self.case("node-suite/x/c", "", ext)))
        self.assertIsNone(parity.joined_with(self.root, "node-suite/x/wasm-a", self.case("node-suite/x/wasm-a")))
        for cid in ("node-suite/async_hooks/a", "node-suite/module/source-map/a"):
            self.assertIsNone(parity.joined_with(self.root, cid, self.case(cid)))
        write(self.root / "tests/parity/expected/node-suite/x/e.txt")
        write(self.root / "tests/parity/expected-exit/node-suite/x/e.txt", "3")
        self.assertIsNone(parity.joined_with(self.root, "node-suite/x/e", self.case("node-suite/x/e")))

    def test_top_level_await_and_packages_share_programs_only_among_themselves(self):
        waits = self.case("node-suite/x/a", "async function f() {\n  await 1;\n}\nconst x = await f();")
        inner = self.case("node-suite/x/b", "async function f() {\n  await 1;\n}")
        self.assertEqual(parity.joined_with(self.root, "node-suite/x/a", waits), ("node-suite", True))
        self.assertEqual(parity.joined_with(self.root, "node-suite/x/b", inner), ("node-suite", False))
        self.assertEqual(parity.joined_with(self.root, "npm/zod/b", inner), ("npm/zod", False))

    def test_only_node_suite_is_joined_unless_asked_and_never_with_alone_or_update(self):
        for root in ("node-suite", "language"):
            for name in "ab":
                self.case(f"{root}/x/{root[0]}{name}")
        alone, node = [["la"], ["lb"], ["na"], ["nb"]], [["la"], ["lb"], ["na", "nb"]]
        for argv, want in (((), node), (("--join-all",), [["la", "lb"], ["na", "nb"]]),
                           (("--alone",), alone), (("--update",), alone), (("--mode", "auto"), alone)):
            with self.subTest(argv):
                code, statuses, compiles, _ = self.joined_run(*argv)
                self.assertEqual((code, set(statuses.values()), compiles), (0, {"pass"}, want))
        self.assertEqual(self.run_cli("--unpinned-oracle", "--join-all", "--mode", "auto")[0], 2)

    def test_a_joined_program_never_imports_a_drive_letter(self):
        case, work = self.case("node-suite/x/a"), self.root / "work"
        work.mkdir()
        specifier = parity.joined_specifier(case, work)
        self.assertNotRegex(specifier, r"^[A-Za-z]:")
        self.assertTrue((work / specifier).samefile(case))

    def test_groups_are_bounded(self):
        cases = [(f"node-suite/x/{i:02}", self.case(f"node-suite/x/{i:02}")) for i in range(parity.JOINED_CASES + 2)]
        self.assertEqual([len(g) for g in parity.join_cases(self.root, cases, False)], [parity.JOINED_CASES, 2])
        self.assertEqual([len(g) for g in parity.join_cases(self.root, cases[:-1], False)], [parity.JOINED_CASES])

    def test_the_group_with_the_longest_file_starts_first(self):
        cases = [(f"node-suite/x/{i:02}", self.case(f"node-suite/x/{i:02}", "/" * 9 if i == parity.JOINED_CASES else ""))
                 for i in range(parity.JOINED_CASES * 2)]
        self.assertEqual([g[0][0] for g in parity.join_cases(self.root, cases, False)],
                         [cases[parity.JOINED_CASES][0], cases[0][0]])

    def test_a_single_case_runs_while_a_joined_program_compiles(self):
        for name, text in (("a", ""), ("b", ""), ("own", "console.log(__dirname);"),
                           ("served", 'import "node:timers"; console.log(__dirname);')):
            self.case(f"node-suite/x/{name}", text)
        ran, real_compile, real_run = {"own": threading.Event(), "served": threading.Event()}, parity.compile_case, \
            parity.run_case

        def compile_case(ctx, cid, *rest):
            if cid.endswith("/joined"):
                for name, event in ran.items():
                    self.assertTrue(event.wait(10), f"{name} waited for the joined program")
            return real_compile(ctx, cid, *rest)

        def run_case(ctx, cid, *rest):
            result = real_run(ctx, cid, *rest)
            if (name := cid.split("/")[-1]) in ran:
                ran[name].set()
            return result

        with mock.patch.object(parity, "compile_case", compile_case), mock.patch.object(parity, "run_case", run_case):
            code, data = self.run_cli("--unpinned-oracle")
        self.assertEqual((code, len(self.statuses(data))), (0, 4))

    def test_what_failed_in_a_joined_program_runs_before_the_other_single_cases(self):
        for name in ("a", "b"):
            self.case(f"node-suite/x/{name}", "// perry-joined-compile-signal")
        for i in range(6):
            self.case(f"node-suite/x/own{i}", "console.log(__dirname);")
        order, real = [], parity.run_apart

        def run_apart(ctx, cid, *rest):
            order.append(cid.split("/")[-1])
            return real(ctx, cid, *rest)

        with mock.patch.object(parity, "run_apart", run_apart):
            code, _ = self.run_cli("--unpinned-oracle", "--jobs", "1")
        self.assertEqual((code, len(order)), (0, 8))
        self.assertLess(max(order.index("a"), order.index("b")), order.index("own3"))

    def test_a_joined_case_that_node_fails_is_not_repeated(self):
        self.case("node-suite/x/a", "// node-signal")
        self.case("node-suite/x/b")
        code, statuses, _, text = self.joined_run()
        self.assertEqual((code, statuses["node-suite/x/a"]), (1, "node_fail"))
        self.assertIn("1 joined programs, 0 of them ran again alone", text)

    def test_a_joined_failure_runs_again_alone_and_only_that_verdict_counts(self):
        for name, module in (("a", ""), ("b", ""), ("timers", 'import "node:timers";\n')):
            self.case(f"node-suite/x/{name}", module + "// node-out: hi\n// perry-out: hi\n"
                      + ("" if name == "b" else "// perry-joined-out: other\n"))
        self.case("node-suite/x/red", "// node-out: hi\n// perry-out: no\n")
        code, statuses, compiles, text = self.joined_run()
        self.assertEqual(code, 1)
        self.assertEqual({c.split("/")[-1]: s for c, s in statuses.items()},
                         {"a": "pass", "b": "pass", "timers": "pass", "red": "parity_fail"})
        self.assertEqual(compiles, [["a"], ["a", "b", "red", "timers"], ["red"], ["timers"]])
        self.assertIn("4 cases ran in 1 joined programs, 3 of them ran again alone, 2 of those passed only then", text)
        self.assertIn("- node-suite/x/a: parity_fail (", text)

    def test_a_crash_of_one_case_leaves_the_others_their_verdict(self):
        for name in "abc":
            self.case(f"node-suite/x/{name}", "// node-out: hi\n// perry-out: hi\n"
                      + ("// perry-signal\n" if name == "a" else ""))
        code, statuses, compiles, _ = self.joined_run()
        self.assertEqual((code, statuses), (1, {"node-suite/x/a": "crash", "node-suite/x/b": "pass",
                                                "node-suite/x/c": "pass"}))
        self.assertEqual(compiles, [["a"], ["a", "b", "c"]])

    def test_a_joined_program_that_does_not_compile_gives_every_case_its_own(self):
        for directive, status in (("// perry-compile-fail", "compile_fail"), ("// perry-joined-compile-signal", "pass")):
            with self.subTest(directive):
                self.case("node-suite/x/a", directive)
                self.case("node-suite/x/b")
                _, statuses, compiles, _ = self.joined_run()
                self.assertEqual(statuses, {"node-suite/x/a": status, "node-suite/x/b": "pass"})
                self.assertEqual(compiles, [["a"], ["a", "b"], ["b"]])

    def test_a_joined_compile_has_its_own_time_limit(self):
        budgets, real = [], parity.run
        for name in "ab":
            self.case(f"node-suite/x/{name}")

        def run(cmd, timeout, cwd, env, out_path, job=False):
            if not job:
                budgets.append(timeout)
                if timeout == parity.JOINED_COMPILE_TIMEOUT:
                    write(out_path)
                    return 124
            return real(cmd, timeout, cwd, env, out_path, job)

        with mock.patch.object(parity, "run", run):
            code, statuses, _, _ = self.joined_run()
        self.assertEqual((code, set(statuses.values())), (0, {"pass"}))
        self.assertEqual(budgets, [parity.JOINED_COMPILE_TIMEOUT, parity.COMPILE_TIMEOUT, parity.COMPILE_TIMEOUT])

    def test_a_known_failure_keeps_its_own_program(self):
        for name in "abc":
            self.case(f"node-suite/x/{name}", "// node-out: hi\n// perry-out: hi\n")
        self.case("node-suite/x/c", "// node-out: hi\n// perry-out: no\n// perry-joined-out: hi\n")
        self.assertEqual(self.run_cli("--unpinned-oracle", "--update")[0], 0)
        code, statuses, compiles, _ = self.joined_run()
        self.assertEqual((code, statuses["node-suite/x/c"], compiles), (0, "parity_fail", [["a", "b"], ["c"]]))

    def test_a_joined_program_is_deleted_after_its_last_case(self):
        for i in range(parity.JOINED_CASES * 3):
            self.case(f"node-suite/x/{i:02}")
        scratch, most, real = self.tmp / "scratch", 0, parity.run_case
        scratch.mkdir()

        def run_case(*args):
            nonlocal most
            most = max(most, len(list(scratch.glob("*/*/case*"))))
            return real(*args)

        with mock.patch.object(parity, "run_case", run_case), \
                mock.patch.object(parity.tempfile, "tempdir", str(scratch)):
            code, _, compiles, _ = self.joined_run("--jobs", "1")
        self.assertEqual((code, len(compiles), list(scratch.iterdir())), (0, 3, []))
        self.assertLessEqual(most, 2)

    def test_every_run_of_a_workflow_or_release_gives_each_case_its_own_program(self):
        files = [*(ROOT / ".github").rglob("*.yml"), *(ROOT / "scripts/release").rglob("*.sh")]
        calls = [call for file in files for call in re.findall(
            r'python3? \S*parity\.py"? run (?:[^\n]*\\\n)*[^\n]*', file.read_text(encoding="utf-8"))]
        self.assertGreaterEqual(len(calls), 9)
        self.assertEqual([call for call in calls if "--alone" not in call], [])


@unittest.skipIf(parity.WINDOWS, "POSIX signals")
class Times(Repo):
    def test_the_report_keeps_what_each_process_took(self):
        write(self.root / "tests/fixtures/programs/a.ts")
        write(self.root / "tests/fixtures/programs/b.ts")
        write(self.root / "tests/parity/expected/b.txt")
        code, data = self.run_cli("--alone")
        a, b = data["results"]
        for what in ("compile", "node", "perry"):
            self.assertGreater(a[f"{what}_wall"], 0)
            if os.name != "nt":
                self.assertGreater(a[f"{what}_cpu"], 0)
                self.assertGreater(a[f"{what}_mb"], 1)
        self.assertNotIn("node_wall", b, "a kept output has no Node time")
        self.assertIn("perry_wall", b)
        self.assertIn("jobs", data)

    def test_the_times_of_a_joined_case_are_marked_until_it_runs_alone(self):
        ctx = {"times": {}}
        ended = parity.Exit(0)
        ended.spent = {"cpu": 1}
        parity.note({**ctx, "run_env": {}}, "a", "perry", ended)
        self.assertEqual(ctx["times"], {"a": {"joined": True, "perry_cpu": 1}})
        parity.note(ctx, "a", "compile", ended)
        self.assertEqual(ctx["times"], {"a": {"compile_cpu": 1}})

    def test_only_passing_cases_that_ran_alone_are_compared_with_node(self):
        slow = {"perry_cpu": 1.0, "node_cpu": 0.5}
        times = {"slow": slow, "joined": {**slow, "joined": True}, "failed": slow, "kept": {"perry_cpu": 1.0},
                 "tiny": {"perry_cpu": 0.09, "node_cpu": 0.06}, "near": {"perry_cpu": 1.1, "node_cpu": 1.0}}
        results = {**dict.fromkeys(times, "pass"), "failed": "parity_fail"}
        self.assertEqual(parity.slower_than_node(times, results), [(1.0, 0.5, "slow")])

    def test_a_case_is_named_by_the_median_of_three_more_runs(self):
        again = {"slow": [9, 2, 1.5], "once": [9, 0.5, 0.5], "breaks": [9, 9, 9], "long": [9, 9, 9]}
        ctx = {"jobs": 1, "times": {cid: {"compile_wall": 1, "node_wall": 0.5, "perry_wall": 100 if cid == "long"
                                          else 1} for cid in again}}
        before = json.dumps(ctx)

        def run_again(own, cid, path, built, keep):
            own["times"][cid] = {"perry_cpu": again[cid].pop(), "node_cpu": 0.5}
            return "crash" if cid == "breaks" else "pass", ""

        with mock.patch.object(parity, "precompile", lambda ctx, cid, path: (str(self.root / cid),)), \
                mock.patch.object(parity, "run_apart", run_again), \
                parity.ThreadPoolExecutor(1) as pool:
            found = [(9, 0.5, cid) for cid in again]
            confirmed, left = parity.confirm_slow(ctx, dict.fromkeys(again), found, 60, pool)
        self.assertEqual((confirmed, left), ([(2, 0.5, "slow")], [(9, 0.5, "long")]))
        self.assertEqual(json.dumps(ctx), before, "the report keeps the times of the run itself")

    def test_a_slow_case_is_printed_and_leaves_the_run_green(self):
        write(self.root / "tests/fixtures/programs/a.ts")
        row = [(2, 0.5, "a")]
        with mock.patch.object(parity, "slower_than_node", lambda *_: row), \
                mock.patch.object(parity, "confirm_slow", lambda *_: (row, [])), \
                mock.patch.object(parity, "print_slow", wraps=parity.print_slow) as printed:
            self.assertEqual(self.run_cli()[0], 0)
        self.assertEqual(printed.call_args_list[0].args[1], row)
        with mock.patch.object(parity, "confirm_slow", side_effect=OSError("full")):
            self.assertEqual(self.run_cli()[0], 0)

    def test_a_compile_is_measured_against_files_of_its_size(self):
        paths = {str(n): write(self.root / f"{n}.ts", "x" * (n + 1) * 10) for n in range(40)}
        times = {cid: {"compile_cpu": 1.0 if int(cid) < 20 else 8.0} for cid in paths}
        self.assertEqual(parity.slow_compiles(times, paths), [])
        times["3"] = {"compile_cpu": 8.0}
        times["4"] = {"compile_cpu": 8.0, "joined": True}
        self.assertEqual(parity.slow_compiles(times, paths), [(8.0, 1.0, "3")])

    def test_compare_names_what_became_slower_than_the_other_cases(self):
        def report(name, scale=1, compile_scale=1, mode="fast", **changed):
            results = [{"id": f"c{n}", "status": "pass", "perry_cpu": 0.2 * scale, "compile_cpu": 2 * compile_scale}
                       for n in range(5)]
            for row in results:
                row.update(changed.get(row["id"], {}))
            write(self.root / name, json.dumps({"platform": "linux", "mode": mode, "results": results}))
            return str(self.root / name)

        def compare(new):
            out = io.StringIO()
            with mock.patch("sys.stdout", out), mock.patch("sys.stderr", out):
                code = parity.main(["compare", old, new], self.root)
            return code, re.findall(r"  (c\d)$", out.getvalue(), re.M), out.getvalue()

        old = report("old")
        self.assertEqual(compare(report("same", 3))[:2], (0, []))
        self.assertEqual(compare(report("new", 1.4, c1={"perry_cpu": 0.9}, c2={"compile_cpu": 9},
                                        c3={"perry_cpu": 9, "joined": True}))[:2], (0, ["c1", "c2"]))
        code, named, text = compare(report("cached", 1, 0.5, c2={"compile_cpu": 9}))
        self.assertEqual((code, named), (0, []))
        self.assertIn("not compared", text)
        self.assertEqual(compare(report("other", mode="auto"))[0], 2)


class Interrupted(Repo):
    def test_a_stopped_run_leaves_no_process_or_directory(self):
        # The first run fails beside other cases, so the second one is the run alone.
        for lane, shared_exit in (("shared", 0), ("alone", 1)):
            with self.subTest(lane):
                scratch, pids = self.tmp / lane, self.tmp / f"{lane}.pids"
                scratch.mkdir()
                node = write_program(self.tmp / f"{lane}-node", f"""import os, sys, time
if sys.argv[1:] == ["--version"]:
    sys.exit(print("v1.0.0"))
with open({str(pids)!r}, "a") as f:
    f.write(f"{{os.getpid()}}\\n")
if len(open({str(pids)!r}).readlines()) > {shared_exit}:
    time.sleep(4 if {lane!r} == "shared" else 60)
print("only node")
""")
                write(self.root / "tests/fixtures/programs/test_a.ts", 'import "node:timers";\n')
                runner = subprocess.Popen(
                    [sys.executable, "-c", f"""import sys
from pathlib import Path
sys.path.insert(0, {str(parity.SCRIPTS)!r})
import parity
parity.ROOT = Path({str(self.root)!r})
parity.stop_on_sigterm()
if parity.WINDOWS:
    parity.end_children_with_this_run()
sys.exit(parity.main(["run", "--unpinned-oracle", "--jobs", "1", "--report", "r.json"], parity.ROOT))
"""], cwd=self.tmp, env={**os.environ, "NODE_BIN": str(node), "TMPDIR": str(scratch)},
                    stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
                self.addCleanup(runner.kill)
                deadline = time.monotonic() + 30
                while time.monotonic() < deadline and not (
                        pids.exists() and len(pids.read_text().splitlines()) > shared_exit):
                    time.sleep(0.05)
                runner.terminate()
                if parity.WINDOWS:
                    # There `terminate` runs no handler: the job of the runner ends
                    # its processes, and nothing is left to delete its directory.
                    self.assertEqual(runner.wait(timeout=30), 1)
                    self.assertTrue(pids.exists())
                    for pid in pids.read_text().split():
                        listed = subprocess.run(["tasklist", "/NH", "/FI", f"PID eq {pid}"],
                                                capture_output=True, check=True).stdout
                        self.assertNotIn(f" {pid} ".encode(), listed)
                    continue
                self.assertEqual(runner.wait(timeout=30), 143)
                self.assertEqual(list(scratch.iterdir()), [])
                for pid in map(int, pids.read_text().split()):
                    with self.assertRaises(ProcessLookupError):
                        os.kill(pid, 0)


class Companions(unittest.TestCase):
    """A case that names a companion server's port gets that server, once per run."""

    def started(self, sources: dict) -> list:
        with tempfile.TemporaryDirectory() as tmp:
            files = Path(tmp) / "tests/fixtures/programs"
            files.mkdir(parents=True)
            cases = []
            for name, text in sources.items():
                (files / f"{name}.ts").write_text(text)
                cases.append((name, files / f"{name}.ts"))
            with mock.patch.object(parity.subprocess, "Popen") as popen, \
                    mock.patch.object(parity.socket, "create_connection"):
                *_, needed = parity.plan_cases(cases, "fast")
                parity.start_companions(Path(tmp), needed)
            return [Path(call.args[0][1]).name for call in popen.call_args_list]

    def test_a_case_naming_the_echo_port_gets_the_echo_server(self):
        echo = "createConnection(17891 as never, '127.0.0.1' as never);"
        self.assertEqual(self.started({"test_issue_1_a": echo, "test_issue_2_b": echo}),
                         ["test_net_echo_server.py"])

    def test_a_case_naming_no_port_starts_nothing(self):
        self.assertEqual(self.started({"test_gap_x": "console.log(1);"}), [])

    def test_bare_companion_ports_are_not_fixed_port_bindings(self):
        self.assertEqual(self.started({"a": "const p = 17892;", "b": "1178910"}),
                         ["test_net_upgrade_tls_server.py"])

    def test_scheduling_reads_each_source_once_across_both_lanes(self):
        a, b = mock.Mock(spec=Path), mock.Mock(spec=Path)
        a.read_text.return_value = "const p = 17891;"
        b.read_text.return_value = 'import "node:timers"; listen(18993); bind(17892);'
        parallel, serial, _, ports, needed = parity.plan_cases([("a", a), ("b", b)], "auto")
        self.assertEqual((parallel, serial), ([("a", a)], [("b", b)]))
        self.assertEqual(ports, {"a": [], "b": ["17892", "18993"]})
        self.assertEqual(needed, {17891, 17892})
        a.read_text.assert_called_once()
        b.read_text.assert_called_once()


class CompileBudget(unittest.TestCase):
    def test_budget_per_compile_kind(self):
        plain, toolchain, ordinary = "console.log(1);", parity.TOOLCHAIN_TIMEOUT, parity.COMPILE_TIMEOUT
        self.assertEqual(parity.compile_budget(plain, auto=True), toolchain)
        self.assertEqual(parity.compile_budget(plain, auto=False), ordinary)
        self.assertEqual(parity.compile_budget("new WebAssembly.Module(b);", auto=False), toolchain)
        self.assertEqual(parity.compile_budget('import net from "node:net";', auto=False), toolchain)


class ProcessBudget(unittest.TestCase):
    @unittest.skipIf(os.name == "nt" or not Path("/bin/dash").exists(), "needs a POSIX host with dash")
    def test_fork_cap_applies_when_sh_is_dash(self):
        # Ubuntu's /bin/sh is dash, whose ulimit has no -u.
        with tempfile.TemporaryDirectory() as td:
            os.symlink("/bin/dash", Path(td) / "sh")
            env = {**os.environ, "PATH": f"{td}{os.pathsep}{os.environ['PATH']}"}
            with mock.patch.dict(os.environ, env):
                prefix = parity.process_budget()
                done = subprocess.run([*prefix, "true"], capture_output=True, text=True)
        self.assertEqual(done.returncode, 0, done.stderr)

    def budget_without_ps(self, error, **kwargs):
        real_run, stderr = subprocess.run, io.StringIO()

        def run(cmd, *args, **kw):
            if cmd[0] == "ps":
                raise error
            return real_run(cmd, *args, **kw)

        with mock.patch.object(parity.subprocess, "run", run), \
                mock.patch.object(parity, "PS_NOTICE", threading.Lock()), \
                mock.patch("sys.stderr", stderr):
            prefixes = [parity.process_budget(**kwargs) for _ in range(2)]
        return prefixes[0], stderr.getvalue()

    @unittest.skipUnless(sys.platform == "darwin" or sys.platform.startswith("linux"),
                         "no process count without ps")
    def test_without_ps_the_cap_uses_the_measured_count(self):
        for error in (PermissionError(1, "Operation not permitted", "ps"),
                      FileNotFoundError(2, "No such file or directory", "ps")):
            prefix, notice = self.budget_without_ps(error)
            self.assertRegex(notice, r"\Aparity: cannot run ps \(.*\); the fork cap uses (libproc|/proc)\n\Z")
            if os.getuid() == 0:
                continue  # Linux exempts root from RLIMIT_NPROC, so nothing would stop the bomb.
            # A fork bomb whose children all stay alive; `run` reaps them.
            bomb = ("import os, time\nn = 0\ntry:\n"
                    "    for n in range(2000):\n"
                    "        if os.fork() == 0:\n            time.sleep(60)\n            os._exit(0)\n"
                    "except BlockingIOError:\n    print('stopped at', n, flush=True)\n")
            with tempfile.TemporaryDirectory() as td:
                out = Path(td) / "out"
                parity.run([*prefix, sys.executable, "-c", bomb], 30, td, dict(os.environ), out)
                self.assertRegex(out.read_text(encoding="utf-8"), r"\Astopped at \d+\n\Z")

    @unittest.skipIf(os.name == "nt", "no RLIMIT_NPROC on Windows")
    def test_without_any_count_the_cap_is_fixed(self):
        with mock.patch.object(parity.sys, "platform", "freebsd14"):
            prefix, notice = self.budget_without_ps(PermissionError(1, "Operation not permitted", "ps"),
                                                    jobs=4)
        self.assertIn(f"ulimit -u {parity.FALLBACK_PROCESS_COUNT + 200} ", prefix[2])
        self.assertIn("a fixed count of", notice)

    def budget_with_proc(self, *statuses):
        """The budget and notice when /proc lists one process per status text."""
        with tempfile.TemporaryDirectory() as td:
            procs = [Path(td) / str(pid) for pid in range(len(statuses))]
            for proc, status in zip(procs, statuses):
                write(proc / "status", status)
            with mock.patch.object(parity.sys, "platform", "linux"), \
                    mock.patch.object(parity.Path, "glob", return_value=procs):
                return self.budget_without_ps(FileNotFoundError(2, "No such file or directory", "ps"))

    @unittest.skipIf(os.name == "nt", "no RLIMIT_NPROC on Windows")
    def test_proc_counts_threads_by_real_uid(self):
        uid, other = os.getuid(), os.getuid() + 1
        prefix, notice = self.budget_with_proc(f"Uid:\t{uid}\t{other}\t{other}\t{other}\nThreads:\t3\n",
                                               f"Uid:\t{other}\t{uid}\t{uid}\t{uid}\nThreads:\t5\n")
        self.assertIn(f"ulimit -u {3 + 50} ", prefix[2])
        self.assertIn("uses /proc", notice)

    @unittest.skipIf(os.name == "nt", "no RLIMIT_NPROC on Windows")
    def test_a_source_that_cannot_be_read_falls_back_to_the_fixed_cap(self):
        fixed = f"ulimit -u {parity.FALLBACK_PROCESS_COUNT + 50} "
        own = f"Uid:\t{os.getuid()}\t0\t0\t0\nThreads:\t3\n"
        with mock.patch.object(parity.Path, "read_text", side_effect=[own, PermissionError(13, "denied")] * 2):
            prefix, notice = self.budget_with_proc(own, own)
        self.assertIn(fixed, prefix[2])
        self.assertIn("a fixed count of", notice)
        with mock.patch.object(parity.sys, "platform", "darwin"), \
                mock.patch.object(parity.ctypes, "CDLL", side_effect=OSError("image not found")):
            prefix, notice = self.budget_without_ps(PermissionError(1, "Operation not permitted", "ps"))
        self.assertIn(fixed, prefix[2])
        self.assertIn("a fixed count of", notice)

    @unittest.skipIf(os.name == "nt", "no RLIMIT_NPROC on Windows")
    def test_any_other_ps_failure_stops_the_run(self):
        with self.assertRaises(BlockingIOError):
            self.budget_without_ps(BlockingIOError(35, "Resource temporarily unavailable"))
        failed = subprocess.CompletedProcess([], 1, stdout="", stderr="ps: Operation not permitted")
        with mock.patch.object(parity.subprocess, "run", return_value=failed), \
                self.assertRaises(parity.HarnessError):
            parity.process_budget()


class ReviewFixes(Repo):
    def test_compiler_crash_is_a_crash_not_a_compile_failure(self):
        write(self.root / "tests/fixtures/programs" / "test_cc.ts", "// perry-compile-signal\n")
        code, data = self.run_cli("--unpinned-oracle")
        self.assertEqual(code, 1)
        self.assertEqual(self.statuses(data), {"test_cc": "crash"})

    def test_accept_refuses_a_report_from_an_unpinned_oracle(self):
        path = self.root / "r.json"
        path.write_text(json.dumps({"platform": "linux", "mode": "fast", "oracle_override": True,
                                    "results": [{"id": "test_a", "status": "parity_fail"}]}))
        with mock.patch("sys.stdout"), mock.patch("sys.stderr"):
            self.assertEqual(parity.main(["accept", str(path)], root=self.root), 2)
        self.assertFalse((self.root / "tests/parity/snapshots").exists())

    def test_submodule_imports_and_nested_node_suite_cases_run_serially(self):
        self.assertTrue(parity.runs_serially(
            "test_gap_x", 'import { setTimeout } from "node:timers/promises";'))
        self.assertTrue(parity.runs_serially(
            "node-suite/process/ipc/child", 'import { fork } from "node:child_process";'))

    @unittest.skipIf(os.name == "nt", "no RLIMIT_NPROC on Windows")
    def test_fork_cap_headroom_scales_with_workers(self):
        ps = subprocess.CompletedProcess([], 0, stdout="1\n" * 10, stderr="")
        with mock.patch.object(parity.subprocess, "run", return_value=ps):
            caps = [int(re.search(r"ulimit -u (\d+)", parity.process_budget(jobs)[2]).group(1))
                    for jobs in (1, 4)]
        self.assertEqual(caps, [10 + 50, 10 + 200])

    def test_snapshot_and_report_always_write_lf_and_utf8_expected(self):
        snap = self.root / "tests/parity/snapshots/windows-fast/test-files.json"
        parity.write_snapshot(snap, {"test_a": {"status": "parity_fail", "issue": None,
                                                "added": "2026-12-10", "category": "untriaged", "reason": ""}})
        self.assertNotIn(b"\r\n", snap.read_bytes())
        report = self.root / "report.json"
        parity.write_report(report, "windows", {"mode": "fast", "jobs": 1, "load": 0, "times": {}}, "v1.0.0", False, {"test_a": "parity_fail"})
        self.assertNotIn(b"\r\n", report.read_bytes())
        write(self.root / "tests/fixtures/programs/test_utf8.ts", "// perry-out: ✔ ok → done\n")
        (self.root / "tests/parity/expected").mkdir(parents=True, exist_ok=True)
        (self.root / "tests/parity/expected/test_utf8.txt").write_text("✔ ok → done\n", encoding="utf-8")
        code, data = self.run_cli("test-files")
        self.assertEqual(code, 0)
        self.assertEqual(self.statuses(data), {"test_utf8": "pass"})

    def test_every_text_read_and_write_names_utf8_and_lf(self):
        # The host's locale encoding and os.linesep decide any unnamed choice,
        # which on Windows is cp1252 and CRLF; asserting the arguments holds on every host.
        write(self.root / "tests/fixtures/programs/test_a.ts", "// perry-out: ok\n")
        (self.root / "tests/parity/expected").mkdir(parents=True, exist_ok=True)
        (self.root / "tests/parity/expected/test_a.txt").write_text("ok\n", encoding="utf-8")
        (self.root / "tests/parity/expected-exit").mkdir(parents=True, exist_ok=True)
        (self.root / "tests/parity/expected-exit/test_a.txt").write_text("0\n", encoding="utf-8")
        calls = []
        real_read, real_write = Path.read_text, Path.write_text

        def read_text(path, *args, **kwargs):
            calls.append(("read", path.name, kwargs))
            return real_read(path, *args, **kwargs)

        def write_text(path, *args, **kwargs):
            calls.append(("write", path.name, kwargs))
            return real_write(path, *args, **kwargs)

        report = self.root / "report.json"
        with mock.patch.object(Path, "read_text", read_text), \
                mock.patch.object(Path, "write_text", write_text), \
                mock.patch("sys.stdout"), mock.patch("sys.stderr"):
            code = parity.main(["run", "--mode", "fast", "--jobs", "1", "--update",
                                "--report", str(report), "test-files"], root=self.root)
            parity.write_snapshot(self.root / "snap.json", {})
        self.assertEqual(code, 0)
        names = {name for _, name, _ in calls}
        self.assertEqual(sum(1 for _, name, _ in calls if name == "test_a.txt"), 2)
        self.assertTrue({".node-version", "report.json", "snap.json"} <= names, names)
        for op, name, kwargs in calls:
            self.assertEqual(kwargs.get("encoding"), "utf-8", (op, name))
            if op == "write":
                self.assertEqual(kwargs.get("newline"), "\n", (op, name))


class UnifiedProfile(unittest.TestCase):
    def test_union_of_parity_and_node_suite_rules(self):
        text = (
            "▶ suite\n"
            "  ✔ case (1.25ms)\n"
            "  test at file:///repo/a.ts:3:5\n"
            "▶ suite (2.5ms)\n"
            "label: 1:02.345 (m:ss.mmm)\n"
            "    … 3 more identical frames\n"
            "true\n"
            "plain (5ms) text\n"
        )
        self.assertEqual(parity_normalize.normalize_unified_output(text), (
            "▶ suite\n"
            "  ✔ case (<duration>)\n"
            "  test at <location>\n"
            "▶ suite (<duration>)\n"
            "label: <dur:m>\n"
            "1\n"
            "plain (5ms) text\n"
        ))


if __name__ == "__main__":
    unittest.main()
