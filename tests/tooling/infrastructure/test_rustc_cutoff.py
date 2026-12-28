#!/usr/bin/env python3
"""scripts/build/rustc_cutoff.py skips rustc only when every input has the same content."""
from contextlib import chdir, redirect_stderr
import io
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

WRAPPER = Path(__file__).resolve().parents[3] / "scripts/build" / "rustc_cutoff.py"
sys.path.insert(0, str(WRAPPER.parent))
import rustc_cutoff as cutoff

# Counts its runs, and writes a dep-info, an output and a message like rustc.
RUSTC = """#!/bin/sh
echo run >> runs
echo "$@" > arguments
[ -e fail ] && { echo broken >&2; exit 1; }
[ -e slow_edit ] && echo "// saved while rustc ran" >> crates/a/src/lib.rs
rm -f out/a-1.d out/liba-1.rlib
printf 'out/a-1.d: crates/a/src/lib.rs\\n\\ncrates/a/src/lib.rs:\\n\\n# env-dep:SOME_VAR=%s\\n' "$SOME_VAR" > out/a-1.d
cat crates/a/src/lib.rs dep/libdep.rlib > out/liba-1.rlib
echo '{"artifact":"liba-1.rlib"}' >&2
"""


class Cutoff(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        for directory in ("crates/a/src", "out", "dep"):
            (self.root / directory).mkdir(parents=True)
        self.write("rustc", RUSTC)
        (self.root / "rustc").chmod(0o755)
        self.write("crates/a/src/lib.rs", "fn a() {}\n")
        self.write("dep/libdep.rlib", "dep")
        self.assertEqual(self.compile(), 1)

    def write(self, name, text):
        path = self.root / name
        path.write_text(text)
        os.utime(path, (1, 1))

    def compile(self, *extra, source="crates/a/src/lib.rs", status=0,
                suffix=("-C", "extra-filename=-1"), **env):
        """Run the wrapper and return how often rustc has run."""
        run = subprocess.run(
            [sys.executable, WRAPPER, self.root / "rustc", "--crate-name", "a", source,
             *suffix, "--out-dir", "out", "--extern", "dep=dep/libdep.rlib",
             "-L", "dependency=dep", *extra],
            cwd=self.root, env={**os.environ, "SOME_VAR": "1", **env}, capture_output=True, text=True)
        self.assertEqual(run.returncode, status, run.stderr)
        self.stderr = run.stderr
        return len((self.root / "runs").read_text().split())

    def test_equal_inputs_keep_the_output_and_replay_the_messages(self):
        output = self.root / "out/liba-1.rlib"
        for path in output.parent.iterdir():
            path.unlink()  # as Cargo does before it runs rustc
        self.write("crates/a/src/lib.rs", "fn a() {}\n")
        self.assertEqual(self.compile(), 1)
        self.assertIn("artifact", self.stderr)
        self.assertEqual(output.read_text(), "fn a() {}\ndep")
        self.assertGreater(output.stat().st_mtime, 1, "Cargo needs an output newer than its inputs")

    def test_each_changed_input_compiles(self):
        self.write("crates/a/src/lib.rs", "fn b() {}\n")
        self.assertEqual(self.compile(), 2)
        self.write("dep/libdep.rlib", "other")
        self.assertEqual(self.compile(), 3)
        self.assertEqual(self.compile(SOME_VAR="2"), 4)
        self.assertEqual(self.compile("--cfg", "x", SOME_VAR="2"), 5)
        self.write("cutoff/a-1/liba-1.rlib", "damaged")
        self.assertEqual(self.compile("--cfg", "x", SOME_VAR="2"), 6)

    def test_known_miss_does_not_hash_archives_before_rustc(self):
        # A failed compile does not take a new snapshot, so every read is preflight.
        self.write("fail", "")
        self.write("crates/a/src/lib.rs", "fn b() {}\n")
        args = ["--crate-name", "a", "crates/a/src/lib.rs", "-C", "extra-filename=-1",
                "--out-dir", "out", "--extern", "dep=dep/libdep.rlib", "-L", "dependency=dep"]
        with chdir(self.root), mock.patch.dict(os.environ, SOME_VAR="1"), \
                mock.patch.object(cutoff, "file_hash", wraps=cutoff.file_hash) as hashed, \
                redirect_stderr(io.StringIO()):
            self.assertEqual(cutoff.main(str(self.root / "rustc"), args), 1)
        paths = [str(c.args[0]) for c in hashed.call_args_list]
        self.assertIn("crates/a/src/lib.rs", paths)
        self.assertFalse(any(p.endswith(".rlib") for p in paths), paths)

    def test_link_set_and_saved_output_set_must_match(self):
        self.write("dep/extra.a", "new")
        self.assertEqual(self.compile(), 2)
        (self.root / "dep/extra.a").unlink()
        self.assertEqual(self.compile(), 3)
        self.write("cutoff/a-1/extra.o", "new")
        self.assertEqual(self.compile(), 4)
        (self.root / "cutoff/a-1/liba-1.rlib").unlink()
        self.assertEqual(self.compile(), 5)
        (self.root / "cutoff/a-1/a-1.d").write_bytes(b"\xff")
        self.assertEqual(self.compile(), 6)

    def test_a_binary_has_no_suffix(self):
        script = RUSTC.replace("a-1", "a").replace("liba.rlib", "a")
        self.write("rustc", script)
        (self.root / "rustc").chmod(0o755)
        self.assertEqual(self.compile(suffix=()), 2)
        self.assertEqual(self.compile(suffix=()), 2)

    def test_a_failure_is_never_skipped(self):
        self.write("crates/a/src/lib.rs", "fn b() {}\n")
        self.write("fail", "")
        self.assertEqual(self.compile(status=1), 2)
        self.assertEqual(self.compile(status=1), 3)

    def test_a_file_saved_during_the_compile_is_read_again(self):
        self.write("crates/a/src/lib.rs", "fn b() {}\n")
        self.write("slow_edit", "")
        self.assertEqual(self.compile(), 2)
        (self.root / "slow_edit").unlink()
        self.assertEqual(self.compile(), 3)

    def test_only_a_nightly_rustc_gets_the_parallel_frontend(self):
        arguments = self.root / "arguments"
        self.assertNotIn("-Zthreads", arguments.read_text())
        self.compile("-Z", "embed-metadata=no")
        self.assertIn("-Zthreads=8", arguments.read_text())

    def test_a_third_party_crate_goes_straight_to_rustc(self):
        self.write("lib.rs", "")
        for runs in (2, 3):
            self.assertEqual(self.compile(source=str(self.root / "lib.rs")), runs)


if __name__ == "__main__":
    unittest.main()
