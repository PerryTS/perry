#!/usr/bin/env python3
"""`dev_build.sh clone` never makes Cargo keep a build of the other worktree's code."""
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time
import unittest

PROJECT = Path(__file__).resolve().parents[3]
SOURCE = "crates/app/src/main.rs"
INCLUDED = "tests/data.txt"
MAIN = 'fn main() { println!("%s {}", include_str!("../../../tests/data.txt")); }\n'
BUILD = ("cargo", "build", "--offline", "--quiet", "--profile", "perry-dev")


@unittest.skipUnless(sys.platform == "darwin", "the clone needs APFS")
class CloneOfALaterBuild(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.built, self.new = (Path(temp.name).resolve() / name for name in ("built", "new"))
        for name, text in {
            ".gitignore": "target/\n",
            "Cargo.toml": '[workspace]\nmembers = ["crates/app"]\nresolver = "2"\n'
                          '[profile.perry-dev]\ninherits = "release"\n',
            "crates/app/Cargo.toml": '[package]\nname = "app"\nversion = "0.1.0"\nedition = "2021"\n',
            SOURCE: MAIN % "ours",
            INCLUDED: "ours",
        }.items():
            path = self.built / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text)
        (self.built / "scripts/build").mkdir(parents=True)
        for name in ("scripts/dev_build.sh", "scripts/build/dev_target_clone.py", "rust-toolchain.toml"):
            shutil.copy(PROJECT / name, self.built / name)
        self.run_in(self.built, "cargo", "generate-lockfile", "--offline")
        self.run_in(self.built, "git", "init", "-q")
        self.run_in(self.built, "git", "add", ".")
        self.run_in(self.built, "git", "-c", "user.name=t", "-c", "user.email=t@t",
                    "-c", "commit.gpgsign=false", "commit", "-qnm", "base")
        # The new worktree is older than the build that it starts from.
        self.run_in(self.built, "git", "worktree", "add", "-q", "--detach", self.new)
        time.sleep(1.1)

    def run_in(self, cwd, *command):
        env = {k: v for k, v in os.environ.items()
               if k not in ("CARGO_TARGET_DIR", "RUSTC_WRAPPER", "RUSTFLAGS", "CARGO_INCREMENTAL")}
        run = subprocess.run([str(c) for c in command], cwd=cwd, env=env, capture_output=True, text=True)
        self.assertEqual(run.returncode, 0, run.stdout + run.stderr)
        return run.stdout.strip()

    def output_after_clone(self):
        self.run_in(self.built, *BUILD)
        self.run_in(self.new, "scripts/dev_build.sh", "clone", self.built)
        self.run_in(self.new, *BUILD)
        return self.run_in(self.new, "target/perry-dev/app")

    def test_a_source_that_differs_is_compiled(self):
        (self.built / SOURCE).write_text(MAIN % "theirs")
        self.assertEqual(self.output_after_clone(), "ours ours")

    def test_an_included_file_outside_crates_is_read_again(self):
        (self.built / INCLUDED).write_text("theirs")
        self.assertEqual(self.output_after_clone(), "ours ours")


if __name__ == "__main__":
    unittest.main()
