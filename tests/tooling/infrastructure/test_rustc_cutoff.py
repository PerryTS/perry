#!/usr/bin/env python3
"""scripts/build/rustc_cutoff.py skips rustc only when every input has the same content."""
from contextlib import chdir, redirect_stderr
import io
import os
from pathlib import Path
import shutil
import signal
import subprocess
import sys
import tempfile
import time
import unittest
from unittest import mock

WRAPPER = Path(__file__).resolve().parents[3] / "scripts/build" / "rustc_cutoff.py"
sys.path.insert(0, str(WRAPPER.parent))
if os.name == "nt":
    # Windows starts no wrapper by its `#!` line, so scripts/dev_build.sh sets none there.
    print("skipped: rustc_cutoff.py does not run on Windows")
    sys.exit()
import rustc_cutoff as cutoff

# Counts its runs, and writes a dep-info, an output and a message like rustc.
OUT = "target/lane/build/a/1/out"
CUTOFF = "target/lane/build/a/1/cutoff"
RUSTC = """#!/bin/sh
[ "$1" = -vV ] && { cat version; exit; }
echo run >> runs
echo "$@" > arguments
while [ $# -gt 0 ]; do [ "$1" = --out-dir ] && out=$2; shift; done
[ -e fail ] && { echo broken >&2; exit 1; }
[ -e slow_edit ] && echo "// saved while rustc ran" >> crates/a/src/lib.rs
[ -e old_mtime ] && touch -t 200001010000 crates/a/src/lib.rs
rm -f $out/a-1.d $out/liba-1.rlib
printf 'a-1.d: crates/a/src/lib.rs\\n\\ncrates/a/src/lib.rs:\\n\\n# env-dep:SOME_VAR=%s\\n' "$SOME_VAR" > $out/a-1.d
cat crates/a/src/lib.rs dep/libdep.rlib > $out/liba-1.rlib
echo '{"artifact":"liba-1.rlib"}' >&2
[ -e hang ] && { touch hanging; while [ -e hang ]; do sleep 0.05; done; }
exit 0
"""


def environment(**extra):
    """This one without what switches the wrapper on or off."""
    env = {k: v for k, v in os.environ.items()
           if k not in ("CI", "RUSTC_WRAPPER", "PERRY_RUSTC_CUTOFF_DEV")}
    return {**env, **extra}


class Cutoff(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        for directory in ("crates/a/src", OUT, "dep"):
            (self.root / directory).mkdir(parents=True)
        self.write("rustc", RUSTC)
        (self.root / "rustc").chmod(0o755)
        self.write("version", "rustc 1")
        self.write("crates/a/src/lib.rs", "fn a() {}\n")
        self.write("dep/libdep.rlib", "dep")
        self.assertEqual(self.compile(), 1)

    def write(self, name, text):
        path = self.root / name
        path.write_text(text)
        os.utime(path, (1, 1))

    def compile(self, *extra, source="crates/a/src/lib.rs", status=0,
                suffix=("-C", "extra-filename=-1"), out=OUT, **env):
        """Run the wrapper and return how often rustc has run."""
        run = subprocess.run(
            [sys.executable, WRAPPER, self.root / "rustc", "--crate-name", "a", source,
             *suffix, "--out-dir", out, "--extern", "dep=dep/libdep.rlib",
             "-L", "dependency=dep", *extra],
            cwd=self.root, env=environment(**{"SOME_VAR": "1", **env}), capture_output=True, text=True)
        self.assertEqual(run.returncode, status, run.stderr)
        self.stderr = run.stderr
        return len((self.root / "runs").read_text().split())

    def test_equal_inputs_keep_the_output_and_replay_the_messages(self):
        output = self.root / OUT / "liba-1.rlib"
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
        self.write(f"{CUTOFF}/a-1/liba-1.rlib", "damaged")
        self.assertEqual(self.compile("--cfg", "x", SOME_VAR="2"), 6)

    def test_known_miss_does_not_hash_archives_before_rustc(self):
        # A failed compile does not take a new snapshot, so every read is preflight.
        self.write("fail", "")
        self.write("crates/a/src/lib.rs", "fn b() {}\n")
        args = ["--crate-name", "a", "crates/a/src/lib.rs", "-C", "extra-filename=-1",
                "--out-dir", OUT, "--extern", "dep=dep/libdep.rlib", "-L", "dependency=dep"]
        with chdir(self.root), mock.patch.dict(os.environ, environment(SOME_VAR="1"), clear=True), \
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
        self.write(f"{CUTOFF}/a-1/extra.o", "new")
        self.assertEqual(self.compile(), 4)
        (self.root / CUTOFF / "a-1/liba-1.rlib").unlink()
        self.assertEqual(self.compile(), 5)
        (self.root / CUTOFF / "a-1/a-1.d").write_bytes(b"\xff")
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

    def test_a_file_saved_during_the_compile_with_an_old_time_is_read_again(self):
        self.write("crates/a/src/lib.rs", "fn b() {}\n")
        self.write("slow_edit", "")
        self.write("old_mtime", "")
        self.assertEqual(self.compile(), 2)
        (self.root / "slow_edit").unlink()
        (self.root / "old_mtime").unlink()
        self.assertEqual(self.compile(), 3)

    def test_the_toolchain_and_every_named_file_are_inputs(self):
        self.write("version", "rustc 2")
        self.assertEqual(self.compile(), 2)
        self.assertEqual(self.compile(SDKROOT="/other"), 3)
        self.write("exports", "one")
        extra = ("-C", "link-arg=-Wl,--version-script=exports")
        self.assertEqual(self.compile(*extra), 4)
        self.assertEqual(self.compile(*extra), 4)
        self.write("exports", "two")
        self.assertEqual(self.compile(*extra), 5)

    def assert_passes_through(self, out=OUT, extra=(), **env):
        """Two equal builds both compile, with the arguments as given, and leave nothing."""
        (self.root / out).mkdir(parents=True, exist_ok=True)
        shutil.rmtree(self.root / CUTOFF)
        before = len((self.root / "runs").read_text().split())
        for runs in (1, 2):
            self.assertEqual(
                self.compile("-Z", "embed-metadata=no", *extra, out=out, **env), before + runs)
        self.assertNotIn("-Zthreads", (self.root / "arguments").read_text())
        self.assertEqual(list(self.root.rglob("cutoff")), [])
        (self.root / CUTOFF).mkdir()

    def test_every_other_profile_goes_straight_to_rustc(self):
        for name in ("release", "prod", "dist", "debug", "perry-dev"):
            with self.subTest(name):
                self.assert_passes_through(out=f"target/{name}/build/a/1/out")
        # A target directory or a package called lane is not the profile.
        self.assert_passes_through(out="lane/build/release/deps")
        self.assert_passes_through(out="target/release/build/lane/1/out")
        self.assert_passes_through(out="somewhere/else")
        self.assert_passes_through(extra=("-C", "lto=thin"))
        self.assert_passes_through(out="target/release/deps", PERRY_RUSTC_CUTOFF_DEV="1")

    def test_ci_goes_straight_to_rustc(self):
        self.assert_passes_through(CI="true")
        self.assert_passes_through(CI="")
        self.assert_passes_through(
            out="target/perry-dev/build/a/1/out", CI="1", PERRY_RUSTC_CUTOFF_DEV="1")

    def test_perry_dev_needs_the_opt_in_of_dev_build(self):
        out = "target/perry-dev/build/a/1/out"
        (self.root / out).mkdir(parents=True)
        for _ in range(2):
            self.assertEqual(self.compile(out=out, PERRY_RUSTC_CUTOFF_DEV="1"), 2)
        dev_build = WRAPPER.parents[1] / "dev_build.sh"
        self.assertIn("PERRY_RUSTC_CUTOFF_DEV=1", dev_build.read_text())

    def test_the_profile_of_each_cargo_layout(self):
        for path, name in {
            "/t/lane/build/a/1f/out": "lane",
            "/t/x86_64-unknown-linux-gnu/lane/build/a/1f/out": "lane",
            "/t/lane/deps": "lane",
            "/t/x86_64-unknown-linux-gnu/lane/deps": "lane",
            "/t/lane/examples": "lane",
            "/t/lane/build/a-1f": "lane",
            "/lane/release/deps": "release",
            "/lane/release/build/lane/1f/out": "release",
            "/t/lane": None,
            "deps": None,
        }.items():
            self.assertEqual(cutoff.profile(path), name, path)

    def start(self):
        return subprocess.Popen(
            [sys.executable, WRAPPER, self.root / "rustc", "--crate-name", "a",
             "crates/a/src/lib.rs", "-C", "extra-filename=-1", "--out-dir", OUT,
             "--extern", "dep=dep/libdep.rlib", "-L", "dependency=dep"],
            cwd=self.root, env=environment(SOME_VAR="1"), stderr=subprocess.DEVNULL)

    def test_a_build_killed_while_rustc_runs_leaves_nothing(self):
        record = self.root / CUTOFF / "a-1.json"
        self.assertTrue(record.is_file())
        self.write("crates/a/src/lib.rs", "fn b() {}\n")
        self.write("hang", "")
        killed = self.start()
        while not (self.root / "hanging").exists():
            time.sleep(0.02)
        killed.send_signal(signal.SIGKILL)
        killed.wait()
        self.assertTrue((self.root / OUT / "liba-1.rlib").is_file(), "rustc wrote its output")
        self.assertFalse(record.exists())
        # The rustc of the killed build still runs, so the next build waits for it.
        following = self.start()
        time.sleep(0.5)
        self.assertEqual(len((self.root / "runs").read_text().split()), 2)
        (self.root / "hang").unlink()
        self.assertEqual(following.wait(timeout=30), 0)
        self.assertEqual(len((self.root / "runs").read_text().split()), 3)
        self.assertEqual(self.compile(), 3)

    def test_a_store_that_stops_anywhere_leaves_nothing(self):
        """Kill the wrapper, or fail as a full disk does, before each step of the store."""
        args = ["--crate-name", "a", "crates/a/src/lib.rs", "-C", "extra-filename=-1",
                "--out-dir", OUT, "--extern", "dep=dep/libdep.rlib", "-L", "dependency=dep"]
        script = """
import errno, os, sys
sys.path.insert(0, sys.argv[1])
import rustc_cutoff as cutoff
name, call, how = sys.argv[2], int(sys.argv[3]), sys.argv[4]
real, calls = getattr(os, name), 0
def step(*a, **k):
    global calls
    calls += 1
    if calls != call:
        return real(*a, **k)
    if how == "kill":
        os.kill(os.getpid(), 9)
    raise OSError(errno.ENOSPC, "No space left on device")
setattr(os, name, step)
sys.exit(cutoff.main(sys.argv[5], sys.argv[6:]))
"""
        runs = 1
        for how, status in (("kill", -signal.SIGKILL), ("full", 0)):
            for name, call in (("link", 1), ("link", 2), ("fsync", 1), ("replace", 1)):
                with self.subTest(how=how, before=f"{name} {call}"):
                    self.write("crates/a/src/lib.rs", f"fn {how}_{name}_{call}() {{}}\n")
                    run = subprocess.run(
                        [sys.executable, "-c", script, WRAPPER.parent, name, str(call), how,
                         self.root / "rustc", *args],
                        cwd=self.root, env=environment(SOME_VAR="1"), capture_output=True, text=True)
                    self.assertEqual(run.returncode, status, run.stderr)
                    if how == "full":
                        self.assertIn("result not kept", run.stderr)
                    self.assertFalse((self.root / CUTOFF / "a-1.json").exists())
                    self.assertEqual(self.compile(), runs + 2, "reused a half result")
                    self.assertEqual(self.compile(), runs + 2, "the next good build is kept")
                    runs += 2

    def test_a_truncated_record_is_not_used(self):
        record = self.root / CUTOFF / "a-1.json"
        text = record.read_text()
        for size in (0, len(text) // 2):
            record.write_text(text[:size])
            before = len((self.root / "runs").read_text().split())
            self.assertEqual(self.compile(), before + 1)

    def test_an_output_it_cannot_find_is_not_kept(self):
        script = RUSTC.replace('{"artifact":"liba-1.rlib"}', '{"artifact":"elsewhere.o"}')
        self.write("rustc", script)
        (self.root / "rustc").chmod(0o755)
        self.assertEqual(self.compile(), 2)
        self.assertEqual(self.compile(), 3)

    def test_a_lane_crate_gets_exactly_the_arguments_of_cargo(self):
        self.write("rustc", RUSTC.replace('echo "$@" > arguments', 'printf "%s\\n" "$@" > arguments'))
        args = ["--crate-name", "a", "crates/a/src/lib.rs", "-Z", "embed-metadata=no",
                "-C", "extra-filename=-1", "--cfg", 'feature="x y"', "--out-dir", OUT,
                "--extern", "dep=dep/libdep.rlib", "-L", "dependency=dep"]
        subprocess.run([sys.executable, WRAPPER, self.root / "rustc", *args], cwd=self.root,
                       env=environment(SOME_VAR="1"), capture_output=True, check=True)
        self.assertEqual((self.root / "arguments").read_text().splitlines(), args)
        self.assertTrue((self.root / CUTOFF / "a-1.json").is_file(), "the wrapper was on")

    def test_only_a_nightly_perry_dev_build_gets_the_parallel_frontend(self):
        arguments = self.root / "arguments"
        dev = {"out": "target/perry-dev/build/a/1/out", "PERRY_RUSTC_CUTOFF_DEV": "1"}
        (self.root / dev["out"]).mkdir(parents=True)
        self.compile(**dev)
        self.assertNotIn("-Zthreads", arguments.read_text())
        self.compile("-Z", "embed-metadata=no", **dev)
        self.assertIn("-Zthreads=8", arguments.read_text())

    def test_a_third_party_crate_goes_straight_to_rustc(self):
        self.write("lib.rs", "")
        for runs in (2, 3):
            self.assertEqual(self.compile(source=str(self.root / "lib.rs")), runs)


@unittest.skipUnless(shutil.which("cargo") and shutil.which("rustc"), "needs cargo")
class RealCargo(unittest.TestCase):
    """A toy crate with cargo and rustc, whose layout and dep-info are the real ones."""

    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.write("Cargo.toml", """
[workspace]
members = ["crates/toy"]
resolver = "2"
[profile.lane]
inherits = "release"
""")
        self.write("crates/toy/Cargo.toml", """
[package]
name = "toy"
version = "0.1.0"
edition = "2021"
""")
        # Its output names the variable, and its rerun makes cargo compile the crate again.
        self.write("crates/toy/build.rs", """
fn main() {
    println!("cargo:rerun-if-changed=../../rerun");
    println!("cargo:rustc-env=TOY={}", std::fs::read_to_string("../../toy_env").unwrap().trim());
}
""")
        self.write("toy_env", "env1")
        self.write("rerun", "0")
        self.write("crates/toy/src/text.txt", "text1")
        self.write("crates/toy/src/bytes.bin", "bytes1")
        self.source("source1")

    def write(self, name, text):
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)

    def source(self, word):
        self.write("crates/toy/src/main.rs", f"""
fn main() {{
    let bytes = std::str::from_utf8(include_bytes!("bytes.bin")).unwrap();
    println!("{word} {{}} {{}} {{bytes}}", env!("TOY"), include_str!("text.txt"));
}}
""")

    def build(self, profile="lane", **env):
        """Rerun the build script, build, and return what the program prints and
        whether rustc compiled it."""
        time.sleep(0.05)
        self.write("rerun", str(time.time_ns()))
        log = self.root / "rustc.log"
        log.unlink(missing_ok=True)
        real = shutil.which("rustc")
        shim = self.root / "shim/rustc"
        self.write("shim/rustc", f"""#!/bin/sh
case "$*" in *"--crate-name toy "*) echo run >> "{log}";; esac
exec "{real}" "$@"
""")
        shim.chmod(0o755)
        os.utime(shim, (1, 1))
        run = subprocess.run(
            ["cargo", "build", "--offline", "--profile", profile, "--target-dir", "target"],
            cwd=self.root, capture_output=True, text=True, timeout=300,
            env=environment(RUSTC=str(shim), RUSTC_WRAPPER=str(WRAPPER),
                            CARGO_TERM_COLOR="never", **env))
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertIn("Compiling toy", run.stderr, "cargo must ask for the crate")
        program = subprocess.run(
            [self.root / "target" / profile / "toy"], capture_output=True, text=True, check=True)
        return program.stdout.strip(), log.exists()

    def test_lane_reuses_equal_inputs_and_sees_each_changed_one(self):
        self.assertEqual(self.build(), ("source1 env1 text1 bytes1", True))
        self.assertEqual(self.build(), ("source1 env1 text1 bytes1", False))
        self.source("source2")
        self.assertEqual(self.build(), ("source2 env1 text1 bytes1", True))
        self.write("toy_env", "env2")
        self.assertEqual(self.build(), ("source2 env2 text1 bytes1", True))
        self.write("crates/toy/src/text.txt", "text2")
        self.assertEqual(self.build(), ("source2 env2 text2 bytes1", True))
        self.write("crates/toy/src/bytes.bin", "bytes2")
        self.assertEqual(self.build(), ("source2 env2 text2 bytes2", True))
        self.assertEqual(self.build(), ("source2 env2 text2 bytes2", False))

    def test_release_and_ci_always_compile(self):
        for profile, env in (("release", {}), ("lane", {"CI": "true"})):
            with self.subTest(profile=profile, env=env):
                for _ in range(2):
                    self.assertEqual(self.build(profile, **env), ("source1 env1 text1 bytes1", True))
        self.assertEqual(list(self.root.rglob("cutoff")), [])


if __name__ == "__main__":
    unittest.main()
