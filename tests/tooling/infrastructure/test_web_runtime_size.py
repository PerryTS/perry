"""Public CLI checks for the web-runtime size audit."""
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import unittest

SCRIPT = Path(__file__).resolve().parents[3] / "scripts/bench/web_runtime_size.py"


def measure(*args):
    return json.loads(subprocess.check_output([sys.executable, "-B", SCRIPT, *args]))


class SizeAudit(unittest.TestCase):
    def test_section_accounting_includes_framing_and_repeated_sections(self):
        with tempfile.TemporaryDirectory() as tmp:
            module = Path(tmp) / "sample.wasm"
            module.write_bytes(b"\0asm\1\0\0\0" + b"\0\x80\x01\x01x" + bytes(126) + b"\0\2\1x")
            result = measure("--inspect", module)
            self.assertEqual(result["sections"], {"header": 8, "custom:x": 135})
            self.assertEqual(result["raw"], 143)
            self.assertEqual(result["sha256"], hashlib.sha256(module.read_bytes()).hexdigest())
            self.assertEqual(result, measure("--inspect", module))

    @unittest.skipUnless(all(os.getenv(key) for key in ("PERRY_BIN", "PERRY_RUNTIME_DIR", "WASMTIME")),
                         "requires a pinned web-runtime toolchain")
    def test_scratch_experiment_checks_outputs_and_retains_code(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve() / "build"
            report = measure("--out", root)
            expected = {"empty": "", "comment": "", "console": "hello\n",
                        "path": "a/b\n", "timer": "promise\ntimer\n"}
            self.assertEqual(set(report["fixtures"]), set(expected))
            for name, source in [("empty", b""), ("comment", b"// Empty\n")]:
                self.assertEqual((root / name / "app.ts").read_bytes(), source)
                self.assertEqual(report["fixtures"][name]["source_sha256"],
                                 hashlib.sha256(source).hexdigest())
                link_map = (root / name / "link.map").read_text()
                objects = re.escape(str(root / "empty")) + r"/perry-objs-[^/\n]+/"
                self.assertTrue(re.search(objects + r"app_ts\.o:\(", link_map), name)
                support = r"/[^/\s]*perry_synthetic_modules_perry_cjs_[0-9a-f]+_mjs\.o:\("
                self.assertEqual(bool(re.search(support, link_map)), name == "empty", name)
            for name, stdout in expected.items():
                case = report["fixtures"][name]
                for arm in ("baseline", "trimmed"):
                    result = case[arm]
                    for engine in ("host", "wasmtime"):
                        self.assertEqual(result[engine], {"stdout": stdout, "stderr": "", "exit": 0})
                    assets = result["assets"]
                    self.assertEqual(set(assets), {"index.html", "perry-host.js", "app.wasm"})
                    for metric in ("raw", "gzip", "br"):
                        self.assertEqual(result["total"][metric], sum(a[metric] for a in assets.values()))
                before = case["baseline"]["assets"]["app.wasm"]
                after = case["trimmed"]["assets"]["app.wasm"]
                self.assertEqual(after["sections"]["code"], before["sections"]["code"])
                self.assertLess(after["raw"], before["raw"])


if __name__ == "__main__":
    unittest.main()
