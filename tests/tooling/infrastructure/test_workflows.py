"""What the jobs of the workflows must keep: shared builds, retries, caches, WASI commands."""

from __future__ import annotations

import itertools
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

import yaml

sys.path.insert(0, str(Path(__file__).resolve().parents[3] / "scripts/ci"))

import ci_plan

WASI_JOBS = ("wasi-native", "wasi-component-units", "wasi-execution", "wasi-execution-p1", "wasi-components", "wasi-p1-host")


def jobs_of(name):
    return yaml.load(Path(".github/workflows", name).read_text(encoding="utf-8"), Loader=yaml.BaseLoader)["jobs"]


def planned(job):
    return f"contains(fromJSON(needs.plan.outputs.jobs), '{job}')"


class WorkflowTests(unittest.TestCase):
    def test_component_check_analyzes_both_variants_in_a_single_pass(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for target in ("target", "target-instr"):
                lib = root / target / "perry-dev"
                lib.mkdir(parents=True)
                (lib / "libperry_runtime.a").touch()
                (lib / "libperry_stdlib.a").touch()
            native = root / "target/perry-dev"
            manifest = native / "build/perry-runtime-test/out/realm-v1.json"
            manifest.parent.mkdir(parents=True)
            manifest.touch()

            def tool(path, body):
                path.write_text("#!/bin/bash\nset -eu\n" + body)
                path.chmod(0o755)

            for name in ("cargo", "rustup", "python3"):
                tool(root / name, "exit 0")
            tool(native / "perry-gc-effects", """
                echo "$1" >> "$CARGO_TARGET_DIR/calls"
                if [[ $1 == held ]]; then
                  echo held-ok
                  exit "${HELD_EXIT:-0}"
                fi
                test -f "$2/libperry_runtime.a"
                test -f "$2/libperry_runtime_instr.a"
            """)
            env = dict(os.environ, PATH=tmp + os.pathsep + os.environ["PATH"],
                       CARGO_TARGET_DIR=str(root / "target"), PERRY_INSTR_TARGET_DIR=str(root / "target-instr"),
                       COMPONENT_CHECK_UNIT_TESTS="0", WASI_SDK_PATH=tmp, CC_wasm32_wasip2="clang")
            for build_only, held_exit in (("1", "0"), ("1", "1"), ("0", "0"), ("0", "1")):
                calls = root / "target/calls"
                calls.write_text("")
                result = subprocess.run(["bash", "scripts/wasi/component_check.sh"], capture_output=True,
                                        text=True, env=dict(env, PERRY_INSTR_BUILD_ONLY=build_only, HELD_EXIT=held_exit))
                self.assertEqual(result.returncode == 0, held_exit == "0", result.stdout + result.stderr)
                self.assertEqual(calls.read_text().splitlines(), ["sidecars", "held"])

    def test_scoped_parity_reuses_both_builds_even_when_gap_shards_are_off(self):
        owned = ci_plan.plan(event="pull_request", changed=["crates/perry-ext-zlib/src/lib.rs"])["jobs"]
        self.assertIn("parity-scoped", owned)
        self.assertNotIn("gap-suite", owned)

        jobs = jobs_of("test.yml")
        scoped = jobs["parity-scoped"]
        steps = scoped["steps"]
        for producer in ("gap-suite-build", "gap-suite-build-instr"):
            self.assertIn(producer, scoped["needs"])
            self.assertIn(producer, jobs["gate"]["needs"])
            self.assertIn(producer, owned)
            self.assertEqual(jobs[producer]["if"], planned(producer))
            upload = next(s for s in jobs[producer]["steps"] if s.get("uses", "").endswith("/upload-artifact"))
            download = next(s for s in steps if s.get("uses", "").endswith("/download-artifact")
                            and s["with"]["name"] == upload["with"]["name"])
            self.assertEqual(download["with"]["path"], "target/release")
            self.assertEqual(download["if"], "steps.scope.outputs.build_source == 'artifact'")
            self.assertNotIn("continue-on-error", download)
        commands = "\n".join(step.get("run", "") for step in steps)
        for step in steps:
            if "cargo build" in step.get("run", "") or "instr_runtime.sh" in step.get("run", ""):
                self.assertEqual(step["if"], "steps.scope.outputs.build_source == 'local'")
        self.assertLess(commands.index("chmod +x target/release/perry"), commands.index("scripts/parity.py run"))
        self.assertIn("--mode auto", commands)

    def test_scoped_parity_rebuilds_only_for_selected_cases_on_partial_retries(self):
        jobs = jobs_of("test.yml")
        steps = jobs["parity-scoped"]["steps"]
        scope = next(s for s in steps if s.get("id") == "scope")
        for key, job in (("FAST_ATTEMPT", "gap-suite-build"), ("INSTR_ATTEMPT", "gap-suite-build-instr")):
            self.assertEqual(jobs[job]["outputs"]["attempt"], "${{ github.run_attempt }}")
            self.assertEqual(scope["env"][key], "${{ needs." + job + ".outputs.attempt }}")

        # Use the real selector with a deterministic PR file list.
        with tempfile.TemporaryDirectory() as tmp:
            output = Path(tmp, "output")
            for attempt, fast, instr, path, source in (
                ("1", "1", "1", "fs", "artifact"),
                ("2", "2", "2", "fs", "artifact"),
                ("2", "1", "1", "fs", "local"),
                ("2", "1", "2", "fs", "local"),
                ("2", "2", "1", "fs", "local"),
                ("2", "1", "1", "gc", None),
            ):
                output.write_text("")
                env = dict(os.environ, GITHUB_OUTPUT=str(output), GITHUB_RUN_ATTEMPT=attempt,
                           FAST_ATTEMPT=fast, INSTR_ATTEMPT=instr, SUBJECT=path,
                           REPOSITORY="fixture", PR_NUMBER="1", PR_HEAD_SHA="abc")
                stub = """
                python3() {
                  case "$1" in
                    scripts/ci/ci_pr_files.py) echo "crates/perry-runtime/src/$SUBJECT/mod.rs";;
                    *) [[ "${2:-}" == --self-test ]] || command python3 "$@";;
                  esac
                }
                """
                subprocess.run(["bash", "-c", stub + scope["run"]], env=env, check=True, capture_output=True)
                lines = [line for line in output.read_text().splitlines() if line.startswith("build_source=")]
                self.assertEqual(lines, [] if source is None else ["build_source=" + source])

        local = [s for s in steps if s.get("if") == "steps.scope.outputs.build_source == 'local'"]
        self.assertTrue(any(s.get("uses", "").endswith("/perry-rust-cache") for s in local))
        self.assertTrue(any("Free up disk space" in s.get("name", "") for s in local))
        commands = "\n".join(s.get("run", "") for s in local)
        self.assertIn("cargo build-perry --release", commands)
        self.assertIn("scripts/build/instr_runtime.sh", commands)

    def test_scoped_parity_retry_analyzes_both_variants_once(self):
        jobs = jobs_of("test.yml")
        rebuild = next(s["run"] for s in jobs["parity-scoped"]["steps"]
                       if "cargo build-perry --release" in s.get("run", ""))
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            cargo = root / "cargo"
            cargo.write_text("""#!/bin/bash
set -eu
dir=${CARGO_TARGET_DIR:-target}/release
mkdir -p "$dir/build/perry-runtime-test/out"
touch "$dir/build/perry-runtime-test/out/realm-v1.json"
echo "$1" > "$dir/libperry_runtime.a"
""")
            cargo.chmod(0o755)
            analyzer = root / "analyzer"
            analyzer.write_text("""#!/bin/bash
set -eu
echo "$1" >> calls
if [[ $1 == held ]]; then
    echo held-ok
    exit "$HELD_EXIT"
fi
for archive in "$2"/libperry_runtime*.a; do
    cp "$archive" "$archive.gc-effects"
done
""")
            analyzer.chmod(0o755)
            for build_only, held_exit in (("0", "0"), ("1", "17")):
                work = root / build_only
                for script in ("scripts/build/instr_runtime.sh", "scripts/gc_call_effects/sidecars.sh"):
                    (work / script).parent.mkdir(parents=True, exist_ok=True)
                    shutil.copy2(script, work / script)
                env = dict(PATH=tmp + os.pathsep + os.environ["PATH"], GC_EFFECTS_BIN=str(analyzer),
                           PERRY_INSTR_BUILD_ONLY=build_only, HELD_EXIT=held_exit)
                result = subprocess.run(["bash", "-e", "-c", rebuild], cwd=work, env=env,
                                        text=True, capture_output=True)
                self.assertEqual(result.returncode, int(held_exit), result.stdout + result.stderr)
                self.assertEqual((work / "calls").read_text().splitlines(), ["sidecars", "held"])
                for suffix, source in (("", "build-perry"), ("_instr", "build-perry-instr")):
                    sidecar = work / "target/release" / f"libperry_runtime{suffix}.a.gc-effects"
                    self.assertEqual(sidecar.read_text().strip(), source)

    def test_eh_transport_needs_every_worker_throw_on_the_walker(self):
        step = next(step for step in jobs_of("compiler-runtime.yml")["eh-transport"]["steps"]
                    if step.get("name") == "Throws on perry/thread workers")
        checks = step["run"][step["run"].index("stats=$("):]
        stub = """
            set -euo pipefail
            tallies=("$@")
            /tmp/eh_threads() {
              case "$PERRY_EH_WALKER" in
                stats) echo "${tallies[0]}" >&2 ;;
                diff) echo "${tallies[1]}" >&2 ;;
              esac
            }
        """
        for fast, verified in (
                (220, 220), (20, 220), (220, 20), (221, 220), (220, 221), (None, 220), (220, None)
        ):
            with self.subTest(fast=fast, verified=verified):
                result = subprocess.run(
                    ["bash", "-c", stub + checks, "bash",
                     "" if fast is None else f"perry: eh-walker: fast={fast} fallback=0",
                     "" if verified is None else f"perry: eh-walker diff: verified={verified} declined=0"],
                    capture_output=True, text=True)
                self.assertEqual(result.returncode == 0, fast == verified == 220, result.stdout + result.stderr)
                self.assertNotIn("integer expression", result.stderr)

    def test_test262_runs_whenever_its_build_exists(self):
        self.assertEqual(jobs_of("test.yml")["test262"]["if"],
                         "${{ !cancelled() && needs.plan.result == 'success' && needs.gap-suite-build.result == 'success'"
                         " && " + planned("test262") + " }}")

    def test_lint_gates_run_after_a_sibling_lint_step_fails(self):
        # #15737: a step without a status check inherits `success()`, so an
        # earlier failing lint audit skips it and hides what it would report.
        steps = jobs_of("test.yml")["lint"]["steps"]
        first = next(i for i, step in enumerate(steps) if step.get("name") == "Check formatting")
        gates = [step for step in steps[first + 1:] if "run" in step]
        self.assertTrue(any("runtime_abi_check.py --check-wasm-abi --check-native" in step["run"] for step in gates))
        for step in gates:
            with self.subTest(step=step.get("name")):
                self.assertRegex(step.get("if", ""), r"!cancelled\(\)|always\(\)")
                self.assertNotIn("continue-on-error", step)

    def test_required_wasi_job_executes_all_command_suites(self):
        jobs = jobs_of("test.yml")
        for name in WASI_JOBS:
            job = jobs[name]
            self.assertIn(name, jobs["gate"]["needs"])
            required = ["plan", "wasi-execution-p1"] if name == "wasi-p1-host" else "plan"
            self.assertEqual(job["needs"], required)
            if name == "wasi-p1-host":
                self.assertIn(planned(name), job["if"])
            else:
                self.assertEqual(job["if"], planned(name))
            self.assertNotIn("continue-on-error", job)
            for step in job["steps"]:
                self.assertNotIn("continue-on-error", step)
        def commands(name):
            return "\n".join(step.get("run", "") for step in jobs[name]["steps"])
        self.assertIn("wasm_eh", commands("wasi-native"))
        self.assertIn("--features target-wasi", commands("wasi-native"))
        for suite in ["smoke", "acceptance", "gap"]:
            self.assertIn("--suite " + suite, commands("wasi-execution"))
        self.assertIn("wasi_build_runtime.py", commands("wasi-execution"))
        self.assertIn("--features target-wasi", commands("wasi-execution"))
        for suite in ["smoke", "acceptance", "gap"]:
            self.assertIn("--flavour p1 --suite " + suite, commands("wasi-execution-p1"))
        self.assertNotIn("--flavour p1", commands("wasi-execution"))
        self.assertIn("component_check.sh", commands("wasi-components"))
        self.assertIn("component_unit_tests.sh", commands("wasi-component-units"))
        self.assertNotIn("component_unit_tests.sh", commands("wasi-native"))
        self.assertTrue(any(step.get("env", {}).get("COMPONENT_CHECK_UNIT_TESTS") == "0"
                            for step in jobs["wasi-components"]["steps"]
                            if "component_check.sh" in step.get("run", "")))
        keys = {name: next(step["with"]["key"] for step in jobs[name]["steps"]
                           if "rust-cache" in step.get("uses", "")) for name in WASI_JOBS}
        self.assertEqual(len(set(keys.values())), len(WASI_JOBS), keys)
        self.assertTrue(any(step.get("with", {}).get("node-version-file") == ".node-version" for step in jobs["wasi-execution"]["steps"]))

    def test_preview1_host_uses_the_uploaded_kit_even_if_evidence_fails(self):
        jobs = jobs_of("test.yml")
        producer = jobs["wasi-execution-p1"]
        host = jobs["wasi-p1-host"]
        upload = next(s for s in producer["steps"] if s.get("id") == "kit_upload")
        self.assertIn("steps.kit_stage.outcome == 'success'", upload["if"])
        self.assertIn("!cancelled()", upload["if"])
        self.assertEqual(producer["outputs"]["kit_attempt"],
                         "${{ steps.kit_upload.outcome == 'success' && github.run_attempt || '' }}")
        self.assertIn("!cancelled()", host["if"])
        self.assertIn("needs.wasi-execution-p1.outputs.kit_attempt != ''", host["if"])
        self.assertNotIn("needs.wasi-execution-p1.result == 'success'", host["if"])

    def test_preview1_host_installs_only_its_inputs_and_rebuilds_an_old_kit(self):
        jobs = jobs_of("test.yml")
        steps = jobs["wasi-p1-host"]["steps"]
        download = next(s for s in steps if s.get("uses", "").endswith("/download-artifact"))
        self.assertEqual(download["if"], "needs.wasi-execution-p1.outputs.kit_attempt == github.run_attempt")
        self.assertNotIn("continue-on-error", download)
        retry = [s for s in steps if s.get("if") == "needs.wasi-execution-p1.outputs.kit_attempt != github.run_attempt"]
        commands = "\n".join(s.get("run", "") for s in steps if s not in retry)
        self.assertNotIn("--target wasm32-", commands)
        self.assertIn('--sdk-only', commands)
        self.assertNotIn("WASMTIME", commands)
        self.assertIn("rustup target add wasm32-wasip1", [s["run"] for s in retry])
        # A retry builds and validates the exact same kit, not a second recipe.
        for step in jobs["wasi-execution-p1"]["steps"]:
            if step.get("id") in ("p1_runtime", "kit_stage") or "--features target-wasi" in step.get("run", ""):
                self.assertIn(step["run"], [s["run"] for s in retry])
        stage = next(s for s in retry if "ARCHIVE" in s.get("env", {}))
        self.assertEqual(stage["env"]["ARCHIVE"], "${{ steps.p1_runtime.outputs.archive }}")

    def test_preview1_host_sdk_only_does_not_fetch_wasmtime(self):
        # Stub the network and extraction, but drive the real toolchain selection.
        setup = """
        uname() { if [[ $1 == -s ]]; then echo Linux; else echo x86_64; fi; }
        curl() {
          echo "$5" >&2
          if [[ $5 == *wasmtime* ]]; then
            echo "$WASMTIME_SHA256" > "$5"
          else
            echo "$WASI_SDK_SHA256" > "$5"
          fi
        }
        sha256sum() { cat; }
        tar() { :; }
        source scripts/wasi/wasi_toolchain.sh
        """
        for args in ([], ["--sdk-only"]):
            with tempfile.TemporaryDirectory() as tmp:
                result = subprocess.run(["bash", "-c", setup, "bash", tmp, *args],
                                        capture_output=True, text=True, check=True)
                self.assertIn("wasi-sdk-", result.stderr)
                self.assertIn("export WASI_SDK_PATH=", result.stdout)
                self.assertIn("export CC_wasm32_wasip1=", result.stdout)
                self.assertEqual("wasmtime-" in result.stderr, not args)
                self.assertEqual("export WASMTIME=" in result.stdout, not args)

    def test_preview1_host_runs_beside_web_checks_with_the_same_kit(self):
        jobs = jobs_of("test.yml")
        host = jobs["wasi-p1-host"]
        producer = jobs["wasi-execution-p1"]["steps"]
        kit = next(s["with"]["name"] for s in producer if "web-runtime-kit" in s.get("with", {}).get("name", ""))
        self.assertNotIn("p1-host/suite.py", str(producer))
        for name in ("web-runtime-browser", "web-doc-examples", "wasi-p1-host"):
            self.assertEqual(jobs[name]["needs"], ["plan", "wasi-execution-p1"])
            self.assertTrue(any(s.get("uses", "").endswith("/download-artifact")
                                and s["with"]["name"] == kit for s in jobs[name]["steps"]))
        commands = "\n".join(s.get("run", "") for s in host["steps"])
        self.assertIn('test "$ran" -ge 22', commands)
        self.assertIn("p1-host/suite.py", commands)
        self.assertIn("--min-cases 26", commands)
        self.assertTrue(any(s.get("uses", "").endswith("/upload-artifact") and s.get("if") == "always()"
                            and s["with"]["path"] == "target/wasi-validation/" for s in host["steps"]))

    def test_rust_cache_families_have_one_saver_and_reachable_restorers(self):
        # rust-cache keeps the first save of a key, so two savers of one family
        # leave whichever job finished first as the cache the other restores.
        # A job restoring another job's family also needs the saver's runner and
        # the env rust-cache hashes into the key, or it can never hit. Env a step
        # exports through GITHUB_ENV before the cache step is not modelled.
        hashed = ("CARGO", "CC", "CFLAGS", "CXX", "CMAKE", "RUST")
        savers, restorers = {}, []
        for name in ("test.yml", "gc.yml", "compiler-runtime.yml"):
            workflow = yaml.load(Path(".github/workflows", name).read_text(), Loader=yaml.BaseLoader)
            for job_id, job in workflow["jobs"].items():
                matrix = (job.get("strategy") or {}).get("matrix") or {}
                if not isinstance(matrix, dict):
                    matrix = {}
                axes = {k: v for k, v in matrix.items() if k not in ("include", "exclude") and isinstance(v, list)}
                # With axes, include entries merge into the combinations; alone, each is a leg.
                legs = ([dict(zip(axes, combo)) for combo in itertools.product(*axes.values())] if axes
                        else [leg for leg in matrix.get("include") or [] if isinstance(leg, dict)])
                for step in job.get("steps", []):
                    uses = step.get("uses", "")
                    self.assertNotIn("Swatinem/rust-cache", uses, f"{name}/{job_id} bypasses perry-rust-cache")
                    if not uses.endswith("/perry-rust-cache"):
                        continue
                    env = {**(workflow.get("env") or {}), **(job.get("env") or {}), **(step.get("env") or {})}
                    # The action exports CARGO_INCREMENTAL=0 before rust-cache hashes.
                    signature = (job.get("runs-on"), sorted((k, v) for k, v in env.items()
                                                            if k.startswith(hashed) and k != "CARGO_INCREMENTAL"))
                    key = step.get("with", {}).get("key", job_id)
                    if step.get("with", {}).get("save", "false") == "false":
                        restorers.append((key, f"{name}/{job_id}", signature))
                        continue
                    savers.setdefault(key, []).append((f"{name}/{job_id}", signature))
                    runners = [re.sub(r"\$\{\{\s*matrix\.(\w+)\s*\}\}", lambda m: str(leg.get(m.group(1))), str(job.get("runs-on")))
                               for leg in legs]
                    if "matrix." not in key and len(set(runners)) < len(runners):
                        # rust-cache adds the OS and architecture, so only legs on one
                        # runner share the key; they may only if they build the same.
                        builds = [line for s in job.get("steps", []) for line in s.get("run", "").splitlines()
                                  if "cargo " in line or "mbx " in line]
                        build_env = [f"{k}={v}" for s in [job, *job.get("steps", [])] for k, v in (s.get("env") or {}).items()
                                     if k.startswith(hashed)]
                        self.assertFalse([x for x in builds + build_env if "matrix." in x],
                                         f"{name}/{job_id}: matrix legs build differently but share family {key}")
        self.assertEqual({k: [j for j, _ in v] for k, v in savers.items() if len(v) > 1}, {})
        self.assertIn("gap-suite-build", savers)
        # Only families a PR restores may save: in the shared 10 GB budget, a
        # family saved by a cron or sweep job is newer than the PR families and
        # evicts them first (LRU by last access).
        for key, members in savers.items():
            for member, _ in members:
                workflow_name, job_id = member.split("/", 1)
                self.assertEqual(workflow_name, "test.yml", f"{member} saves {key} outside the PR workflow")
                self.assertIn("pr", ci_plan.JOBS[job_id].tiers, f"{member} saves {key} but does not run on pull requests")
        for key, job, signature in restorers:
            self.assertIn(key, savers, f"{job} restores {key}, which no job saves")
            self.assertEqual(signature, savers[key][0][1], f"{job} cannot hit {key} saved by {savers[key][0][0]}")

    def test_every_dated_nightly_is_the_pinned_toolchain(self):
        root = Path(__file__).resolve().parents[3]
        pinned = re.search(r'^channel = "(.+)"', (root / "rust-toolchain.toml").read_text(), re.M)[1]
        used = {(path.name, date) for path in (root / ".github/workflows").glob("*.yml")
                for date in re.findall(r"nightly-\d{4}-\d\d-\d\d", path.read_text())}
        self.assertTrue(used)
        self.assertEqual({(name, date) for name, date in used if date != pinned}, set())

    def test_rust_cache_key_carries_the_weekly_epoch(self):
        # cache-on-failure can save a near-empty entry that rust-cache never
        # replaces; the epoch in the key bounds its life to a week.
        action = yaml.load(Path(".github/actions/perry-rust-cache/action.yml").read_text(), Loader=yaml.BaseLoader)
        steps = action["runs"]["steps"]
        self.assertTrue(any('PERRY_CACHE_EPOCH=$(date -u +%G-W%V)' in s.get("run", "") and "GITHUB_ENV" in s.get("run", "")
                            for s in steps))
        cache = next(s for s in steps if s.get("uses", "").endswith("Swatinem/rust-cache"))
        self.assertIn("PERRY_CACHE_EPOCH", cache["with"]["env-vars"].split())
        self.assertEqual(cache["with"]["cache-on-failure"], "true")

    def test_vendored_rust_cache_cleanup_keeps_listed_build_std_crates(self):
        # The "Perry patch" in the vendored rust-cache: without it every restore
        # rebuilds std, because build-std units are absent from cargo metadata.
        node = shutil.which("node")
        if node is None:
            self.skipTest("node is not installed")
        chunks = sorted(Path(".github/actions/perry/Swatinem/rust-cache/dist").glob("cleanup-*.js"))
        self.assertEqual(len(chunks), 1, "re-vendoring renamed the cleanup chunk; update this test")
        dist = chunks[0].resolve()
        with tempfile.TemporaryDirectory() as tmp:
            profile = Path(tmp, "target", "debug")
            entries = ["deps/libcore-1a.rlib", "deps/librustc_std_workspace_core-2b.rlib", "deps/libfoo-3c.rlib",
                       ".fingerprint/core-1a/x", ".fingerprint/rustc-std-workspace-core-2b/x", ".fingerprint/foo-3c/x",
                       "build/std-4d/out", "build/foo-5e/out"]
            for entry in entries:
                Path(profile, entry).parent.mkdir(parents=True, exist_ok=True)
                Path(profile, entry).write_text("")
            script = Path(tmp, "clean.mjs")
            # The bundle exports cleanTargetDir under the minified name `c` (see its export list).
            script.write_text(f"import {{ c as cleanTargetDir }} from {json.dumps(dist.as_uri())};\n"
                              "await cleanTargetDir(process.argv[2], [], false);\n")
            env = dict(os.environ, PERRY_RUST_CACHE_KEEP="core rustc-std-workspace-core std")
            subprocess.run([node, str(script), str(Path(tmp, "target"))], check=True, env=env, capture_output=True)
            kept = sorted(p.relative_to(profile).as_posix() for p in profile.rglob("*") if p.is_file())
        self.assertEqual(kept, sorted(e for e in entries if "foo" not in e))


if __name__ == "__main__":
    unittest.main()
