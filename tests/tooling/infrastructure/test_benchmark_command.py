"""benchmarks/bench.py: every case is found and readable, and the release limits decide as written."""
import json
import tempfile
import unittest
from pathlib import Path

from benchmarks import bench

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


if __name__ == "__main__":
    unittest.main()
