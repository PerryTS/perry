"""benchmarks/bench.py: every case is found and readable, and the release limits decide as written."""
import contextlib
import io
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from benchmarks import bench
from benchmarks.bench import page

LIMITS = {"ms_pct": 20, "rss_pct": 30}


def case(ms, rss_kb=10_000, mad=0, node=None):
    entry = {"status": "ok", "perry": {"ms": ms, "rss_kb": rss_kb, "ms_mad": mad}}
    return {**entry, "node": {"ms": node}} if node else entry


def verdict(old, new, nodes=(None, None)):
    return bench.judge(old, new, LIMITS, *nodes)[0]


class Cases(unittest.TestCase):
    def test_every_case_has_a_valid_header(self):
        cases = bench.find_cases()
        self.assertGreater(len(cases), 50)
        for source in cases.values():
            bench.header(source)

    def test_every_baseline_case_exists_and_ci_measures_it(self):
        baseline = json.loads(bench.BASELINE.read_text(encoding="utf-8"))
        self.assertEqual(set(baseline["cases"]) - set(bench.find_cases()), set())
        self.assertEqual(baseline["limits"], LIMITS)
        workflow = (bench.ROOT / ".github/workflows/compiler-runtime.yml").read_text(encoding="utf-8")
        measured = workflow.split("bench.py run ")[1].split("\\")[0].split()
        self.assertEqual({c.split("/")[0] for c in baseline["cases"]} - set(measured), set())

    def test_selection_by_subject_case_and_path(self):
        self.assertIn("json/readonly", bench.find_cases(["json"]))
        self.assertEqual(list(bench.find_cases(["benchmarks/json/readonly.ts"])), ["json/readonly"])
        with self.assertRaises(SystemExit):
            bench.find_cases(["no-such-subject"])

    def test_wrong_sizes_are_refused(self):
        with tempfile.TemporaryDirectory() as tmp:
            source = Path(tmp) / "x.ts"
            source.write_text("// sizes: 5 5\n", encoding="utf-8")
            with self.assertRaises(ValueError):
                bench.header(source)

    def test_an_operation_counts_the_difference_of_the_sizes(self):
        with tempfile.TemporaryDirectory() as tmp:
            source = Path(tmp) / "x.ts"
            source.write_text("// sizes: 5 25\n// operation: one row, read, 1000 per unit\n// peer: hello\n", encoding="utf-8")
            self.assertEqual(bench.header(source), ([5, 25], "hello", {"name": "one row, read", "count": 20_000}))
            self.assertEqual(bench.operation([5, 25], "one request"), {"name": "one request", "count": 20})
            source.write_text("// sizes: 5 25\n", encoding="utf-8")
            with self.assertRaises(ValueError):
                bench.header(source)


class TemporaryFiles(unittest.TestCase):
    def test_what_a_program_leaves_goes_with_its_run(self):
        folders = []

        def program(outcome):
            def measured(cmd, cwd, env):
                folder = Path(env["TMPDIR"])
                self.assertEqual({env["TEMP"], env["TMP"]}, {str(folder)})
                (folder / "perry-bench-1.in").write_text("x", encoding="utf-8")
                folders.append(folder)
                if isinstance(outcome, BaseException):
                    raise outcome
                return outcome
            return mock.patch.object(bench, "measure", measured)

        for outcome in ({"exit": 0}, {"exit": "timeout"}):
            with program(outcome):
                self.assertEqual(bench.once(["x"], 1, None, "."), outcome)
        with program(KeyboardInterrupt()), self.assertRaises(KeyboardInterrupt):
            bench.once(["x"], 1, None, ".")
        self.assertEqual(len(set(folders)), 3)
        self.assertFalse(any(folder.exists() for folder in folders))

    @unittest.skipIf(os.name == "nt", "bench.py measures on macOS and Linux")
    def test_the_file_benchmark_leaves_nothing(self):
        source = bench.HERE / "async/file-copy.ts"
        with tempfile.TemporaryDirectory() as tmp, mock.patch.object(tempfile, "tempdir", tmp):
            sample = bench.once(["node", "--experimental-strip-types", "--no-warnings", str(source)], 1, None, tmp)
            self.assertEqual(sample["exit"], 0, sample)
            self.assertEqual(os.listdir(tmp), [])


class Limits(unittest.TestCase):
    def test_time(self):
        self.assertEqual(verdict(case(100), case(119)), "ok")
        self.assertEqual(verdict(case(100), case(121)), "regression")
        self.assertEqual(verdict(case(100), case(79)), "improved")

    def test_time_inside_the_noise(self):
        self.assertEqual(verdict(case(2), case(2.9)), "ok")
        self.assertEqual(verdict(case(100, mad=10), case(130)), "ok")

    def test_a_slower_machine_is_not_a_regression(self):
        old, new = case(100, node=50), case(140, node=70)
        self.assertEqual(verdict(old, new, ("v26", "v26")), "ok")
        self.assertEqual(verdict(old, new, ("v24", "v26")), "regression")

    def test_memory(self):
        self.assertEqual(verdict(case(100, 100_000), case(100, 131_000)), "regression")
        self.assertEqual(verdict(case(100, 5_000), case(100, 8_000)), "ok")

    def test_spread(self):
        runs = [{"ms": ms, "instructions": n, "rss_kb": 100} for ms, n in ((10, 1000), (12, 1010), (11, 990))]
        got = bench.summary(runs)
        self.assertEqual((got["ms"], got["instructions"], got["instructions_spread_pct"], got["ms_mad"]), (11, 1000, 2.0, 1))


def result(day, build="perry-dev", **cases):
    entries = {n: c if isinstance(c, dict) else {"status": "ok", "perry": {
        "instructions": c, "instructions_spread_pct": 0.1, "ms": 5, "rss_kb": 9000}} for n, c in cases.items()}
    return {"schema": 1, "date": f"2026-01-{day:02}T00:00:00", "commit": f"{day:040}", "machine": "m", "build": build,
            "runs": 3, "engines": {}, "cases": entries}


class Page(unittest.TestCase):
    def slower(self, *results):
        return list(page.worse(page.compare(page.like(results, results[-1]), results[-1])))

    def test_a_slowdown_beyond_the_noise(self):
        self.assertEqual(self.slower(result(1, a=100e6, b=100e6), result(2, a=102e6, b=104e6)), ["b"])

    def test_a_wide_spread_hides_a_small_change(self):
        noisy = result(2, a=104e6)
        noisy["cases"]["a"]["perry"]["instructions_spread_pct"] = 6
        self.assertEqual(self.slower(result(1, a=100e6), noisy), [])

    def test_only_the_same_machine_and_build_compare(self):
        self.assertEqual(self.slower(result(1, "release", a=100e6), result(2, a=200e6)), [])

    def test_a_case_compares_with_the_last_run_that_has_it(self):
        self.assertEqual(self.slower(result(1, a=100e6), result(2, b=1e6), result(3, a=200e6)), ["a"])

    def test_a_case_that_broke_is_on_top(self):
        results = [result(1, a=100e6), result(2, a={"status": "wrong output", "why": "x"})]
        self.assertIn("| a | does not work any more |", page.top(results))

    def test_time_decides_without_a_counter(self):
        old, new = {"ms": 100, "ms_spread_pct": 2}, {"ms": 115, "ms_spread_pct": 3}
        self.assertEqual([c[0] for c in page.changes(old, new)], ["time"])
        self.assertEqual(page.changes(old, {**new, "ms_spread_pct": 20}), [])

    def test_small_steps_add_up(self):
        results = [result(day, a=100e6 * 1.02**day) for day in range(1, 6)]
        self.assertEqual(self.slower(*results), [])
        self.assertIn("Slower little by little", page.top(results))

    def test_the_page_shows_every_case_and_its_trend(self):
        text = page.page([result(1, **{"s/a": 100e6}), result(2, **{"s/a": 150e6, "compile/x": {"status": "ok", "perry": {"compile_ms": 5}}})])
        self.assertIn("| a | 150 M | ▁█ |", text)

    def test_the_cost_of_one_operation_worst_first(self):
        def one(perry, node, name):
            sides = {side: {"instructions": n, "ms": ms, "rss_kb": 1} for side, (n, ms) in (("perry", perry), ("node", node))}
            return {"status": "ok", "operation": {"name": name, "count": 1000}, **sides}
        now = result(1, **{
            "a/fine": one((1e6, 1), (2e6, 2), "one call"), "b/good": one((1e6, 1), (1e6, 1), "one row"),
            "b/bad": one((30e6, 4), (10e6, -1), "one request"), "b/plain": 5})
        text = page.operations(now)
        self.assertIn("| one request (`bad`) | 4.00 µs | - | - | 30.0 k | 10.0 k | 3.00 |", text)
        self.assertIn("| one call (`fine`) | 1.00 µs | 2.00 µs | 0.50 | 1.00 k | 2.00 k | 0.50 |", text)
        self.assertEqual(sorted(("### b", "`bad`", "`good`", "### a"), key=text.index), ["### b", "`bad`", "`good`", "### a"])
        self.assertNotIn("plain", text)
        now["cases"]["b/bad"]["perry"]["ms_spread_pct"] = 101
        self.assertIn("| one request (`bad`) | - | - | - | 30.0 k |", page.operations(now))
        text = page.operations(now)
        self.assertIn(text, page.page([now]))
        self.assertEqual(page.operations(result(1, a=5)), "")

    def test_the_second_measurement_decides(self):
        first, second = result(1, a=120e6)["cases"]["a"], result(1, a=100e6)["cases"]["a"]
        self.assertEqual(bench.lower(first, second)["perry"]["instructions"], 100e6)


class BrokenRuns(unittest.TestCase):
    def test_a_run_that_stops_half_way_is_refused(self):
        with tempfile.TemporaryDirectory() as folder:
            out, baseline = Path(folder, "out.json"), Path(folder, "baseline.json")
            baseline.write_text(json.dumps({"commit": "x", "limits": LIMITS, "engines": {}, "cases": {"gc/binary-trees": case(100)}}))
            quiet = contextlib.redirect_stdout(io.StringIO())
            argv = ["bench.py", "run", "gc/binary-trees", "http/hello", "--perry", sys.executable, "--against", "", "--out", str(out)]
            with quiet, mock.patch.object(sys, "argv", argv), mock.patch.object(bench, "row", return_value=""), \
                    mock.patch.object(bench, "run_case", side_effect=[case(100), KeyboardInterrupt]), self.assertRaises(KeyboardInterrupt):
                bench.main()
            self.assertEqual(json.loads(out.read_text())["cases"]["gc/binary-trees"]["status"], "ok")
            with quiet, mock.patch.object(sys, "argv", ["bench.py", "check", str(out), "--baseline", str(baseline)]):
                self.assertEqual(bench.main(), 1)

    @unittest.skipIf(os.name == "nt", "the watchdog of bench.py stops a Unix process group")
    def test_a_server_that_hangs_is_a_failed_run(self):
        silent = "import time; time.sleep(60)"
        no_answer = "import socket,sys,time; s=socket.create_server(('127.0.0.1',int(sys.argv[2]))); print('up',flush=True); time.sleep(60)"
        for program in (silent, no_answer):
            with self.subTest(program), mock.patch.object(bench, "TIMEOUT_S", 2), mock.patch.object(bench, "counted", lambda cmd: (cmd, None)):
                sample = bench.once([sys.executable, "-c", program], 1, "hello", bench.HERE)
                self.assertEqual(sample["exit"], "killed")


class Publish(unittest.TestCase):
    def git(self, *cmd):
        who = ("-c", "user.name=t", "-c", "user.email=t@localhost")
        return subprocess.run(["git", *who, *cmd], cwd=self.root / "work", capture_output=True, text=True, check=True).stdout.strip()

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        (self.root / "work").mkdir()
        subprocess.run(["git", "init", "-q", "--bare", self.root / "remote"], check=True)
        self.git("init", "-q")
        self.git("remote", "add", "origin", str(self.root / "remote"))
        (self.root / "work/old.json").write_text("{}")
        self.git("add", ".")
        self.git("commit", "-q", "-m", "old")
        self.git("push", "-q", "origin", "HEAD:refs/heads/benchmarks")

    def tip(self):
        return self.git("ls-remote", "origin", "refs/heads/benchmarks").split()[0]

    def run_all(self, measured, *more):
        measured["perry"] |= {"compile_ms": 5, "ms_spread_pct": 0}
        text = io.StringIO()
        argv = ["bench.py", "run", "--perry", sys.executable, "--against", "", "--commit", "c" * 40, "--history", str(self.root / "history"), *more]
        with contextlib.redirect_stdout(text), mock.patch.object(sys, "argv", argv), mock.patch.object(bench, "ROOT", self.root / "work"), \
                mock.patch.object(bench, "find_cases", return_value={"s/a": None}), mock.patch.object(bench, "run_case", return_value=measured):
            return bench.main(), text.getvalue()

    def test_a_complete_run_adds_the_page_and_its_result(self):
        before = self.tip()
        self.assertEqual(self.run_all(case(5), "--publish")[0], 0)
        after = self.tip()
        files = self.git("ls-tree", "--name-only", after).splitlines()
        self.assertEqual((len(files), files[1:]), (3, ["README.md", "old.json"]))
        self.assertEqual(self.git("log", "-1", "--format=%P %an %cn", after), f"{before} perry-benchmarks perry-benchmarks")
        self.assertEqual(self.git("status", "--porcelain"), "")

    def test_an_incomplete_run_publishes_nothing(self):
        before = self.tip()
        for status in ("failed", "wrong output", "skipped"):
            code, text = self.run_all({**case(5), "status": status, "why": "x"}, "--publish")
            self.assertEqual((code, self.tip()), (1, before))
            self.assertIn("Nothing published", text)

    def test_nothing_is_pushed_without_the_option(self):
        before = self.tip()
        self.assertEqual(self.run_all(case(5))[0], 0)
        self.assertEqual(self.tip(), before)

    def test_part_of_the_cases_cannot_be_published(self):
        with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit), \
                mock.patch.object(sys, "argv", ["bench.py", "run", "strings", "--history", "x", "--publish"]):
            bench.main()


if __name__ == "__main__":
    unittest.main()
