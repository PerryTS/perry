#!/usr/bin/env python3
"""Exercise the real offline CLI and its place in lint, without compiling Rust."""
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[3]
SCRIPT = ROOT / "scripts/check/tokio_inventory.py"
WORKFLOW = ROOT / ".github/workflows/test.yml"
CLEAN_LOCK = 'version = 4\n\n[[package]]\nname = "serde"\nversion = "1.0.0"\n'
DIRTY_LOCK = CLEAN_LOCK + '''
[[package]]
name = "wasm-bindgen-futures"
version = "0.4.79"
dependencies = ["tokio"]

[[package]]
name = "tokio"
version = "1.53.3"
'''


def job(name):
    match = re.search(rf"^  {re.escape(name)}:\n(.*?)(?=^  [\w-]+:|\Z)",
                      WORKFLOW.read_text(), re.M | re.S)
    if not match:
        raise AssertionError(f"missing CI job {name}")
    return "\n".join(line for line in match.group(1).splitlines()
                     if not line.lstrip().startswith("#"))


class TokioGateTests(unittest.TestCase):
    def test_offline_cli_rejects_regressions_without_cargo_or_mutation(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            subprocess.run(["git", "init", "--quiet", str(root)], check=True)
            (root / "Cargo.toml").write_text("[workspace]\nmembers = []\n")
            scripts = root / "scripts/check/baselines"
            scripts.mkdir(parents=True)
            baseline = scripts / "tokio_inventory.json"
            baseline.write_text(json.dumps({"edges": [], "lockfile": {}, "not_tokio": []}))
            binary = root / "bin"
            binary.mkdir()
            cargo = binary / "cargo"
            cargo.write_text('#!/bin/sh\nprintf invoked > "$NO_TOKIO_CARGO_MARKER"\nexit 97\n')
            cargo.chmod(0o755)
            env = {**os.environ, "PATH": str(binary) + os.pathsep + os.environ["PATH"],
                   "NO_TOKIO_CARGO_MARKER": str(root / "cargo-ran")}

            def run(expected, *flags):
                before = {str(p): p.read_bytes() for p in root.rglob("*")
                          if p.is_file() and ".git" not in p.parts}
                result = subprocess.run([sys.executable, str(SCRIPT), *flags], cwd=root,
                                        env=env, capture_output=True, text=True, timeout=30)
                self.assertEqual(result.returncode, expected, result.stdout + result.stderr)
                self.assertFalse((root / "cargo-ran").exists(), "offline ban invoked Cargo")
                after = {str(p): p.read_bytes() for p in root.rglob("*")
                         if p.is_file() and ".git" not in p.parts}
                self.assertEqual(before, after, "the check mutated repository inputs")

            lock = root / "Cargo.lock"
            lock.write_text(CLEAN_LOCK)
            run(0, "--offline")
            lock.write_text(DIRTY_LOCK)
            run(1, "--offline")
            run(1, "--update")  # Baseline refresh cannot legitimize Tokio.
            lock.write_text(CLEAN_LOCK)
            nested = root / "fixture/host"
            nested.mkdir(parents=True)
            manifest = nested / "Cargo.toml"
            manifest.write_text('''[package]
name = "nested"
version = "1.0.0"
[target.'cfg(target_os = "emscripten")'.dev-dependencies]
alias = { package = "tokio", version = "1", optional = true }
''')
            run(1, "--offline")
            manifest.write_text('[package]\nname = "nested"\nversion = "1.0.0"\n')
            (nested / "Cargo.lock").write_text(DIRTY_LOCK)
            run(1, "--offline")
            (nested / "Cargo.lock").write_text(CLEAN_LOCK)
            run(0, "--offline")

    def test_the_ban_is_a_step_of_lint(self):
        lint = job("lint")
        for command in ("scripts/check/tokio_inventory.py --offline", "tests/tooling/infrastructure/test_tokio_gate.py"):
            step = next(s for s in re.split(r"(?m)^      - ", lint) if command in s)
            self.assertIn("!cancelled()", step)
            self.assertNotIn("continue-on-error", step)
            self.assertNotIn("|| true", step)
        self.assertIn("      - lint\n", job("gate"))


if __name__ == "__main__":
    unittest.main()
