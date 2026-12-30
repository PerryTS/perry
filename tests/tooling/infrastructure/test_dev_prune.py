#!/usr/bin/env python3
"""Every local build drops the variants that the newest builds did not use, and nothing else."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import unittest

PROJECT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(PROJECT / "scripts/build"))
import dev_prune  # noqa: E402

HOUR = 3600


class Prune(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve() / "tree"
        self.out = self.root / "target/perry-dev"
        self.out.mkdir(parents=True)
        self.now = time.time()

    def unit(self, name, hours_ago, crate="app", cached=True):
        """A unit last used `hours_ago`, and the incremental cache that it wrote."""
        unit = self.out / "build" / crate / name
        mark = unit / "fingerprint" / f"lib-{crate}"
        mark.parent.mkdir(parents=True, exist_ok=True)
        mark.write_text("")
        cache = self.out / "incremental" / f"{crate}-{name}"
        cache.mkdir(parents=True, exist_ok=True)
        for path in (mark, cache):
            os.utime(path, (self.now - hours_ago * HOUR,) * 2)

    def builds(self, *hours_ago):
        (self.out / ".dev-builds").write_text("".join(f"{self.now - h * HOUR}\n" for h in hours_ago))

    def left(self):
        return ({unit.name for unit in (self.out / "build/app").iterdir()},
                {cache.name.removeprefix("app-") for cache in (self.out / "incremental").glob("*")})

    def test_the_variants_of_the_last_three_builds_stay(self):
        self.builds(9, 7, 5, 3)
        for name, used in (("a", 8), ("b", 6), ("c", 4), ("d", 2)):
            self.unit(name, used)
        self.assertEqual(dev_prune.prune(self.root)[1], 2)
        self.assertEqual(self.left(), ({"b", "c", "d"},) * 2)

    def test_builds_of_the_same_variants_count_as_one(self):
        self.builds(9, 7, 5, 4, 3, 2)
        for name, used in (("a", 8), ("b", 6), ("c", 1.5)):
            self.unit(name, used)
        dev_prune.prune(self.root)
        self.assertEqual(self.left(), ({"a", "b", "c"},) * 2)

    def test_nothing_goes_before_three_builds_are_known_or_within_the_hour(self):
        for name, used in (("a", 90), ("b", 0.4), ("c", 0.3), ("d", 0.2), ("e", 0.1)):
            self.unit(name, used)
        self.builds(0.35, 0.25)
        dev_prune.prune(self.root)
        self.assertEqual(len(self.left()[0]), 5)
        self.builds(0.35, 0.25, 0.15)
        dev_prune.prune(self.root)
        self.assertEqual(self.left(), ({"b", "c", "d", "e"},) * 2)

    def test_clean_keeps_the_last_build_without_its_incremental_cache(self):
        self.builds(0.3, 0.1)
        self.unit("a", 0.2)
        self.unit("b", 0.05)
        (self.root / "target-instr").mkdir()
        dev_prune.main(self.root, ["clean"])
        self.assertEqual(self.left(), ({"b"}, set()))
        self.assertFalse((self.root / "target-instr").exists())
        self.assertFalse((self.root / "target/.dev-trash").exists())

    def test_the_trash_goes_while_the_build_runs(self):
        self.builds(9, 7, 5, 3)
        for name, used in (("a", 8), ("b", 6), ("c", 4), ("d", 2)):
            self.unit(name, used)
        dev_prune.main(self.root, [])
        deadline = time.monotonic() + 30
        while (self.root / "target/.dev-trash").exists() and time.monotonic() < deadline:
            time.sleep(0.05)
        self.assertFalse((self.root / "target/.dev-trash").exists())

    def test_a_running_build_keeps_everything(self):
        self.builds(9, 7, 5, 3)
        for name, used in (("a", 8), ("b", 6), ("c", 4), ("d", 2)):
            self.unit(name, used)
        # Another process: a lock is no obstacle to the process that holds it.
        holder = subprocess.Popen(
            [sys.executable, "-c", "import sys; sys.path.insert(0, sys.argv[1]); import dev_prune\n"
             "held = dev_prune.lock(sys.argv[2]); print('held', flush=True); sys.stdin.read()",
             str(PROJECT / "scripts/build"), str(self.out / ".cargo-lock")],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
        try:
            self.assertEqual(holder.stdout.readline().strip(), "held")
            self.assertEqual(dev_prune.prune(self.root), (None, 0))
            with self.assertRaises(SystemExit):
                dev_prune.prune(self.root, clean=True)
            self.assertEqual([len(names) for names in self.left()], [4, 4])
        finally:
            holder.communicate()
        self.assertEqual(dev_prune.prune(self.root)[1], 2)

    def link(self, path, destination):
        path.parent.mkdir(parents=True, exist_ok=True)
        if os.name == "nt":
            subprocess.run(["cmd", "/c", "mklink", "/J", str(path), str(destination)],
                           check=True, capture_output=True)
        else:
            path.symlink_to(destination, target_is_directory=True)

    def test_nothing_outside_the_target_of_this_tree_is_deleted(self):
        other = self.root.parent / "other"
        # Links inside target/ that lead to another tree, at each level of the scan.
        for name in ("package/unit/fingerprint", "cache"):
            (other / name).mkdir(parents=True)
            (other / name / "file").write_text("mine")
        self.builds(9, 7, 5, 3)
        for name, used in (("a", 8), ("b", 6), ("c", 4), ("d", 2)):
            self.unit(name, used)
        self.link(self.out / "build/app/linked", other / "package/unit")
        self.link(self.out / "build/linked", other / "package")
        self.link(self.out / "incremental/app-linked", other / "cache")
        # Deleted together with its unit, which must not follow it.
        self.link(self.out / "build/app/a/out", other)
        dev_prune.main(self.root, ["clean"])
        self.assertNotIn("a", self.left()[0])
        for name in ("package/unit/fingerprint", "cache"):
            self.assertEqual((other / name / "file").read_text(), "mine")

    def test_a_linked_target_is_refused(self):
        other = self.root.parent / "other"
        self.builds(9, 7, 5, 3)
        self.unit("a", 8)
        self.out.parent.rename(other)
        self.link(self.root / "target", other)
        # The build itself goes on.
        self.assertEqual(dev_prune.prune(self.root), (None, 0))
        with self.assertRaises(SystemExit):
            dev_prune.main(self.root, ["clean"])
        self.assertTrue((other / "perry-dev/build/app/a").is_dir())

    def test_a_linked_directory_of_target_is_refused(self):
        for name in ("build", "incremental"):
            with self.subTest(name):
                self.builds(9, 7, 5, 3)
                self.unit("a", 90)
                other = self.root.parent / f"other-{name}"
                (self.out / name).rename(other)
                self.link(self.out / name, other)
                before = sorted(other.rglob("*"))
                self.assertEqual(dev_prune.prune(self.root), (None, 0))
                with self.assertRaises(SystemExit):
                    dev_prune.main(self.root, ["clean"])
                self.assertEqual(sorted(other.rglob("*")), before)
                (self.out / name).rmdir() if os.name == "nt" else (self.out / name).unlink()

    @unittest.skipIf(os.name == "nt", "Windows refuses to rename a directory with an open file")
    def test_clean_keeps_everything_while_a_process_uses_it(self):
        self.builds(0.3, 0.1)
        self.unit("a", 0.2)
        instr = self.root / "target-instr"
        instr.mkdir()
        for used in (instr / "lock", self.out / "build/app/a/program"):
            with used.open("w") as file:
                holder = subprocess.Popen(["sleep", "60"], stdout=file)
            try:
                with self.assertRaises(SystemExit):
                    dev_prune.main(self.root, ["clean"])
            finally:
                holder.kill()
                holder.wait()
            self.assertEqual(self.left()[0], {"a"})
            self.assertTrue(instr.is_dir())


class CargoMarksUse(unittest.TestCase):
    """The configuration of the repository makes Cargo record each use of a unit."""

    def test_an_unchanged_build_touches_its_units(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp).resolve()
            for name, text in {
                "Cargo.toml": '[workspace]\n[package]\nname = "app"\nversion = "0.1.0"\nedition = "2021"\n'
                              '[profile.perry-dev]\ninherits = "release"\n',
                "src/lib.rs": "",
                "rust-toolchain.toml": (PROJECT / "rust-toolchain.toml").read_text(encoding="utf-8"),
            }.items():
                path = root / name
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(text, encoding="utf-8")
            build = ["cargo", "build", "--offline", "--quiet", "--profile", "perry-dev",
                     "--config", "unstable.mtime-on-use=true"]
            env = {k: v for k, v in os.environ.items()
                   if k not in ("CARGO_TARGET_DIR", "RUSTC_WRAPPER", "RUSTFLAGS")}
            subprocess.run(build, cwd=root, env=env, check=True)
            before = time.time()
            subprocess.run(build, cwd=root, env=env, check=True)
            used = [used for _, used, crates in dev_prune.units(root / "target/perry-dev") if "app" in crates]
            self.assertEqual(len(used), 1)
            self.assertGreaterEqual(used[0], before - 0.1)
        config = (PROJECT / ".cargo/config.toml").read_text(encoding="utf-8")
        self.assertIn("\nmtime-on-use = true\n", config)


if __name__ == "__main__":
    unittest.main()
