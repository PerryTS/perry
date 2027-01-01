"""Exercise empty live heaps and the collection log end to end."""
import json
import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest import mock

from benchmarks.gates.gc_ratchet.gc_ratchet import (
    RatchetError, measure,
)


COMPILER = r'''
import json, os, pathlib, sys
source = pathlib.Path(sys.argv[1])
output = pathlib.Path(sys.argv[sys.argv.index("-o") + 1])
config = json.loads(source.read_text())
with open("compiles.jsonl", "a") as log:
    log.write(json.dumps({"output": str(output)}) + "\n")
program = "#!" + sys.executable + "\n"
program += "config = " + repr(config) + "\n"
program += r"""
import os, sys
traced = os.environ.get("PERRY_GC_LOG") == "1"
if traced and config.get("trace_exit"):
    sys.exit(87)
print("wrong" if traced and config.get("trace_wrong_output") else "probe:empty")
for key, value in config["metrics"].items():
    print("#gcmetric " + key + "=" + str(value), file=sys.stderr)
if traced:
    print("[gc-log] kind=minor trigger=ArenaBytes why=- pause_us=1 freed=640 old=0", file=sys.stderr)
"""
output.write_text(program)
output.chmod(0o755)
'''


@unittest.skipIf(os.name == "nt", "the fake compiler and probes are shebang scripts")
class MeasurementRuntimeTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.perry = self.root / "perry"
        self.perry.write_text("#!" + sys.executable + "\n" + COMPILER)
        self.perry.chmod(0o755)
        self.probes = self.root / "probes"
        self.probes.mkdir()
        self.source = self.probes / "01_empty.ts"
        self.config = {"metrics": {
            "heap_used_bytes": 0, "heap_total_bytes": 4096, "rss_bytes": 8192,
        }}
        env = {k: v for k, v in os.environ.items() if not k.startswith("PERRY_")}
        patch = mock.patch.dict(os.environ, env, clear=True)
        patch.start()
        self.addCleanup(patch.stop)

    def run_measure(self):
        self.source.write_text(json.dumps(self.config))
        return measure(perry=self.perry, probes_dir=self.probes, repeats=3,
                       node=None, warmup=0)

    def test_zero_live_bytes_keep_real_collection_counters(self):
        payload = self.run_measure()
        metrics = payload["probes"]["01_empty"]["metrics"]
        self.assertEqual(metrics["heap_used_bytes"]["samples"], [0, 0, 0])
        self.assertEqual(metrics["freed_bytes"]["samples"], [640, 640])
        compiles = [json.loads(line) for line in
                    (self.probes / "compiles.jsonl").read_text().splitlines()]
        self.assertEqual(len(compiles), 1, "the counted pass runs the timed binary")

    def test_an_empty_heap_may_have_no_mapped_region(self):
        self.config["metrics"]["heap_total_bytes"] = 0
        metrics = self.run_measure()["probes"]["01_empty"]["metrics"]
        self.assertEqual(metrics["heap_total_bytes"]["samples"], [0, 0, 0])

    def test_a_heap_total_below_the_used_bytes_fails(self):
        self.config["metrics"].update(heap_used_bytes=640, heap_total_bytes=0)
        with self.assertRaisesRegex(RatchetError, "heap total below"):
            self.run_measure()

    def test_missing_or_invalid_memory_measurements_still_fail(self):
        for metric, value in (("heap_used_bytes", None), ("heap_used_bytes", -1),
                              ("heap_total_bytes", None), ("heap_total_bytes", -1), ("rss_bytes", 0)):
            with self.subTest(metric=metric, value=value):
                old = self.config["metrics"].pop(metric)
                if value is not None:
                    self.config["metrics"][metric] = value
                with self.assertRaises(RatchetError):
                    self.run_measure()
                self.config["metrics"][metric] = old

    def test_trace_failure_or_different_output_is_not_silent(self):
        for fault in ("trace_exit", "trace_wrong_output"):
            with self.subTest(fault=fault):
                self.config[fault] = True
                with self.assertRaisesRegex(RatchetError, "traced probe"):
                    self.run_measure()
                del self.config[fault]

if __name__ == "__main__":
    unittest.main()
