"""Focused offline checks for Actions category routing and path matching."""

from __future__ import annotations

import json
import re
import unittest

import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[3] / 'scripts/ci'))

from actions_plan import load_catalog, path_matches, select


CATALOG = load_catalog()
WASI_JOBS = ("wasi-native", "wasi-component-units", "wasi-execution", "wasi-execution-p1", "wasi-components", "wasi-p1-host")


def selected(category: str, event_name: str, event: dict, ref: str = "refs/heads/main",
             paths: list[str] | None = None, suite: str | None = None) -> list[str]:
    result = select(category, event_name, event, ref, paths, suite, CATALOG)
    return [key for key, value in json.loads(result["plan"]).items() if key != "module_inputs" and value]


class PathPatternTests(unittest.TestCase):
    def test_single_star_does_not_cross_directory_boundary(self):
        self.assertTrue(path_matches(["npm/*.json"], ["npm/manifest.json"]))
        self.assertFalse(path_matches(["npm/*.json"], ["npm/dir/manifest.json"]))

    def test_double_star_matches_zero_or_more_directories(self):
        self.assertTrue(path_matches(["**/Cargo.toml"], ["Cargo.toml"]))
        self.assertTrue(path_matches(["**/Cargo.toml"], ["crates/perry/Cargo.toml"]))

    def test_ordered_exclusions_can_be_reincluded(self):
        patterns = ["docs/**", "!docs/generated/**", "docs/generated/README.md"]
        self.assertTrue(path_matches(patterns, ["docs/index.md"]))
        self.assertFalse(path_matches(patterns, ["docs/generated/page.md"]))
        self.assertTrue(path_matches(patterns, ["docs/generated/README.md"]))


class CategoryRoutingTests(unittest.TestCase):
    def test_workflow_contract_has_41_owned_modules_and_seven_parents(self):
        categories = CATALOG["categories"]
        self.assertEqual(len(categories), 11)
        self.assertEqual(len({category['entrypoint'] for category in categories.values()}), 7)
        files = [module["file"] for c in categories.values() for module in c["modules"]]
        self.assertEqual(len(files), 41)
        self.assertEqual(len(set(files)), 41)

    def test_windows_parity_snapshots_is_an_isolated_manual_suite(self):
        result = select("ci", "workflow_dispatch", {}, suite="windows-parity-snapshots", catalog=CATALOG)
        self.assertEqual(result["run_core"], "false")
        self.assertEqual(selected("ci", "workflow_dispatch", {}, suite="windows-parity-snapshots"),
                         ["windows-parity-snapshots"])
        self.assertNotIn("windows-parity-snapshots", selected("ci", "workflow_dispatch", {}, suite="core"))
        event = {"action": "synchronize", "pull_request": {"base": {"ref": "main"}}}
        self.assertNotIn("windows-parity-snapshots", selected("ci", "pull_request", event,
                         paths=["scripts/parity.py"]))
        self.assertNotIn("windows-parity-snapshots", selected("ci", "push", {"ref": "refs/heads/main"}))
        self.assertNotIn("windows-parity-snapshots", selected("ci", "schedule", {"schedule": "0 4 * * *"}))

    def test_native_host_qualification_is_an_isolated_manual_suite(self):
        result = select("ci", "workflow_dispatch", {}, suite="wasi-hosts", catalog=CATALOG)
        self.assertEqual(result["run_core"], "false")
        self.assertEqual(selected("ci", "workflow_dispatch", {}, suite="wasi-hosts"), ["wasi-hosts"])
        event = {"action": "synchronize", "pull_request": {"base": {"ref": "main"}}}
        self.assertNotIn("wasi-hosts", selected("ci", "pull_request", event,
                         paths=["scripts/wasi/wasi_host_qualification.py"]))

    def test_native_host_summary_rejects_every_non_success(self):
        import os
        from pathlib import Path
        import subprocess
        import yaml
        workflow = yaml.load(Path(".github/workflows/test.yml").read_text(), Loader=yaml.BaseLoader)
        job = workflow["jobs"]["wasi-hosts"]
        self.assertIn("always()", job["if"])
        self.assertIn("wasi-hosts__qualify", job["needs"])
        for outcome in ["success", "failure", "cancelled", "skipped", None]:
            needs = {} if outcome is None else {"wasi-hosts__qualify": {"result": outcome}}
            result = subprocess.run(["bash", "-c", job["steps"][0]["run"]],
                capture_output=True, text=True, env=dict(os.environ,
                CHILD_JOB_IDS=job["env"]["CHILD_JOB_IDS"], JOB_RESULTS=json.dumps(needs)))
            self.assertEqual(result.returncode == 0, outcome == "success", result.stdout + result.stderr)
        qualify = workflow["jobs"]["wasi-hosts__qualify"]
        self.assertEqual(len(qualify["strategy"]["matrix"]["include"]), 3)
        self.assertNotIn("continue-on-error", qualify)
        for step in qualify["steps"]:
            self.assertNotIn("continue-on-error", step)

    def test_each_gc_cron_selects_only_its_suite(self):
        for module in CATALOG["categories"]["gc"]["modules"]:
            for trigger in module["original_events"].get("schedule", []):
                with self.subTest(module=module["id"], cron=trigger["cron"]):
                    self.assertEqual(selected("gc", "schedule", {"schedule": trigger["cron"]}),
                                     [module["id"]])

    def test_shared_cron_is_scoped_to_category(self):
        cron = "17 3 * * *"
        self.assertEqual(selected("integration", "schedule", {"schedule": cron}), ["next-app-route"])
        self.assertEqual(selected("compatibility", "schedule", {"schedule": cron}), ["node-core-subset"])

    def test_each_catalog_cron_is_parented_and_selects_its_owner(self):
        for key, category in CATALOG["categories"].items():
            expected: dict[str, list[str]] = {}
            for module in category["modules"]:
                for entry in module.get("original_events", {}).get("schedule", []):
                    expected.setdefault(entry["cron"], []).append(module["id"])
            for cron, modules in expected.items():
                with self.subTest(category=key, cron=cron):
                    self.assertEqual(selected(key, "schedule", {"schedule": cron}), modules)

    def test_gc_dispatch_all_selects_all_six_suites(self):
        actual = selected("gc", "workflow_dispatch", {}, suite="all")
        self.assertEqual(len(actual), 6)
        self.assertEqual(len(selected("gc","workflow_dispatch",{},suite="all")),6)

    def test_unknown_schedule_fails_closed(self):
        with self.assertRaisesRegex(ValueError, "unrecognized gc schedule"):
            selected("gc", "schedule", {"schedule": "1 1 * * *"})

    def test_pr_router_guards_cover_every_catalog_label(self):
        import yaml
        for key in ("gc", "compiler-runtime", "compatibility"):
            with self.subTest(category=key):
                category = CATALOG["categories"][key]
                labels = {m.get("pr_label") for m in category["modules"]
                          if "pull_request" in m["original_events"]}
                self.assertNotIn(None, labels, "An ungated PR suite needs an ungated router")
                terms = ["github.event_name != 'pull_request'"]
                for label in sorted(labels):
                    terms.extend([f"github.event.label.name == '{label}'",
                                  f"contains(github.event.pull_request.labels.*.name, '{label}')"])
                path = Path(".github/workflows") / category["entrypoint"]
                jobs = yaml.load(path.read_text(), Loader=yaml.BaseLoader)["jobs"]
                guard = jobs[category.get("route_job", "route")].get("if", "")
                self.assertIn("(" + " || ".join(terms) + ")", guard.split(" && "))

    def test_extended_suites_are_labelled_and_not_unlabelled_by_router(self):
        event = {"action": "synchronize", "pull_request": {"base": {"ref": "main"}}}
        selected_ids = selected("gc", "pull_request", event, paths=["crates/perry-runtime/src/gc/mod.rs"])
        self.assertEqual(selected_ids, [])
        labels = {module["id"]: module.get("pr_label") for module in CATALOG["categories"]["gc"]["modules"]}
        self.assertTrue(all(label == "run-extended-tests" for label in labels.values()))
        event["pull_request"]["labels"]=[{"name":"run-extended-tests"}]
        selected_ids=selected("gc","pull_request",event,paths=["crates/perry-runtime/src/gc/mod.rs"])
        self.assertIn("gc-ratchet",selected_ids)
        self.assertEqual(selected("gc","pull_request",{"action":"labeled","label":{"name":"skip-changelog"},"pull_request":{"base":{"ref":"main"},"labels":[{"name":"run-extended-tests"}]}},paths=["crates/perry-runtime/src/gc/mod.rs"]),[])

    def test_component_check_analyzes_both_variants_in_a_single_pass(self):
        import os
        import subprocess
        import tempfile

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

    def test_component_and_wasi_evidence_changes_select_wasi_suite(self):
        event = {"action": "synchronize", "pull_request": {
            "base": {"ref": "main"}, "labels": [{"name": "run-extended-tests"}]}}
        for path in ["crates/perry-wit/src/guest_c.rs",
                     "crates/perry-component-host/src/resources.rs",
                     "crates/perry-abi/src/component_guest.rs",
                     "tests/integration/wasi/components/values/world.wit",
                     "scripts/wasi/component_check.sh",
                     "tests/integration/wasi/component_acceptance/component_guest_acceptance.py",
                     "tests/integration/wasi/component_acceptance/component_reader_acceptance.py",
                     "tests/integration/wasi/component_acceptance/component_producer_acceptance.py",
                     "scripts/wasi/wasi_run.py", "tests/tooling/infrastructure/test_wasi_run.py",
                     "tests/integration/wasi/acceptance/tcp.ts"]:
            with self.subTest(path=path):
                self.assertIn("wasi-check", selected("compatibility", "pull_request", event, paths=[path]))

    def test_cc_parity_uses_its_separate_label(self):
        event={"action":"synchronize","pull_request":{"base":{"ref":"main"},"labels":[]}}
        paths=["crates/perry-codegen/src/lib.rs"]
        self.assertNotIn("cc-parity",selected("compiler-runtime","pull_request",event,paths=paths))
        event["pull_request"]["labels"]=[{"name":"run-cc-parity"}]
        self.assertIn("cc-parity",selected("compiler-runtime","pull_request",event,paths=paths))

    def test_ci_docs_pr_still_requires_core_gate(self):
        event = {"action": "opened", "pull_request": {"base": {"ref": "main"}}}
        result = select("ci", "pull_request", event, "refs/pull/7/merge", ["docs/src/index.md"], catalog=CATALOG)
        self.assertEqual(result["run_core"], "true")
        self.assertIn("core", json.loads(result["plan"]))

    def test_ci_v_tag_keeps_core_full_run_and_no_auxiliaries(self):
        event={"ref":"refs/tags/v0.5.1657"}
        result=select("ci","push",event,"refs/tags/v0.5.1657",catalog=CATALOG)
        self.assertEqual(result['run_core'],'true')
        self.assertEqual([k for k, v in json.loads(result['plan']).items() if v], ["core"])

    def test_core_and_auxiliary_ci_parent_jobs_preserve_gate_shape(self):
        from pathlib import Path
        import yaml

        workflow = yaml.load(Path(".github/workflows/test.yml").read_text(), Loader=yaml.BaseLoader)
        jobs = workflow["jobs"]
        self.assertIn("gate", jobs)
        self.assertIn("pr-gate", jobs["gate"]["name"])
        self.assertIn("full-suite-gate", jobs["gate"]["name"])
        self.assertNotIn("core-pr-gate", jobs["gate"]["name"])
        full = jobs["gate"]
        self.assertIn("plan", full.get("needs", []))
        self.assertIn("route", full.get("needs", []))
        self.assertIn("always()", full["if"])
        self.assertIn("github.event_name == 'pull_request'", full["if"])
        self.assertIn("route_result", full["steps"][0]["run"])
        self.assertTrue({"lint", "check", "warnings", "cargo-test", "security-audit"}.issubset(set(full["needs"])))
        self.assertEqual(jobs["security-weekly"]["name"], "security-weekly / suite result")
        self.assertIn("needs.route.outputs.plan", jobs["security-weekly"]["if"])
        for module, display_name in {
            "coverage": "coverage / suite result",
            "zizmor": "zizmor / suite result",
            "native-result-ledger": "native-result-ledger / suite result",
            "npm-launcher": "npm-launcher / suite result",
            "wasi-hosts": "wasi-hosts / suite result",
            "windows-parity-snapshots": "windows-parity-snapshots / suite result",
        }.items():
            self.assertEqual(jobs[module]["name"], display_name)

    def test_scoped_parity_reuses_both_builds_even_when_gap_shards_are_off(self):
        import yaml
        from ci_plan import plan

        owned = plan("pull_request", "refs/pull/1/merge", changed=["crates/perry-runtime/src/fs/mod.rs"])
        self.assertTrue(owned["jobs"]["parity_scoped"])
        self.assertFalse(owned["gap"]["run"])
        self.assertTrue(owned["jobs"]["gap_suite"])

        jobs = yaml.load(Path(".github/workflows/test.yml").read_text(), Loader=yaml.BaseLoader)["jobs"]
        scoped = jobs["parity-scoped"]
        steps = scoped["steps"]
        for producer in ("gap-suite-build", "gap-suite-build-instr"):
            self.assertIn(producer, scoped["needs"])
            self.assertIn(producer, jobs["gate"]["needs"])
            self.assertEqual(jobs[producer]["if"], "fromJSON(needs.plan.outputs.plan).jobs.gap_suite")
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
        import os
        import subprocess
        import tempfile
        import yaml

        jobs = yaml.load(Path(".github/workflows/test.yml").read_text(), Loader=yaml.BaseLoader)["jobs"]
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
        import os
        import shutil
        import subprocess
        import tempfile
        import yaml

        jobs = yaml.load(Path(".github/workflows/test.yml").read_text(), Loader=yaml.BaseLoader)["jobs"]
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

    def test_gate_requires_planned_scoped_parity_when_a_producer_skips(self):
        import os
        import subprocess
        import yaml

        jobs = yaml.load(Path(".github/workflows/test.yml").read_text(), Loader=yaml.BaseLoader)["jobs"]
        self.assertIn("parity-scoped", jobs["gate"]["needs"])
        for planned, outcome in [(True, "skipped"), (True, "success"), (False, "skipped")]:
            needs = {
                "route": {"result": "success"}, "tokio-ban": {"result": "success"},
                "plan": {"result": "success", "outputs": {"plan": json.dumps({"jobs": {"parity_scoped": planned}})}},
                "parity-scoped": {"result": outcome},
            }
            result = subprocess.run(["bash", "-c", jobs["gate"]["steps"][0]["run"]],
                                    env=dict(os.environ, NEEDS=json.dumps(needs), TIER="pr"),
                                    capture_output=True, text=True)
            self.assertEqual(result.returncode == 0, not planned or outcome == "success", result.stdout + result.stderr)

    def test_test262_runs_whenever_its_build_exists(self):
        from pathlib import Path
        import yaml
        workflow = yaml.load(Path(".github/workflows/test.yml").read_text(), Loader=yaml.BaseLoader)
        self.assertEqual(workflow["jobs"]["test262"]["if"],
                         "${{ !cancelled() && needs.plan.result == 'success' && needs.gap-suite-build.result == 'success'"
                         " && fromJSON(needs.plan.outputs.plan).jobs.test262 }}")

    def test_lint_gates_run_after_a_sibling_lint_step_fails(self):
        # #15737: a step without a status check inherits `success()`, so an
        # earlier failing lint audit skips it and hides what it would report.
        from pathlib import Path
        import yaml
        workflow = yaml.load(Path(".github/workflows/test.yml").read_text(encoding="utf-8"), Loader=yaml.BaseLoader)
        steps = workflow["jobs"]["lint"]["steps"]
        first = next(i for i, step in enumerate(steps) if step.get("name") == "Check formatting")
        gates = [step for step in steps[first + 1:] if "run" in step]
        self.assertTrue(any("runtime_abi_check.py --check-wasm-abi --check-native" in step["run"] for step in gates))
        for step in gates:
            with self.subTest(step=step.get("name")):
                self.assertRegex(step.get("if", ""), r"!cancelled\(\)|always\(\)")
                self.assertNotIn("continue-on-error", step)

    def test_required_wasi_job_executes_all_command_suites(self):
        from pathlib import Path
        import yaml
        workflow = yaml.load(Path(".github/workflows/test.yml").read_text(), Loader=yaml.BaseLoader)
        jobs = workflow["jobs"]
        for name in WASI_JOBS:
            job = jobs[name]
            self.assertIn(name, jobs["gate"]["needs"])
            required = ["plan", "wasi-execution-p1"] if name == "wasi-p1-host" else "plan"
            self.assertEqual(job["needs"], required)
            planned = "needs.plan.result == 'success' && fromJSON(needs.plan.outputs.plan).jobs.wasi_execution"
            if name == "wasi-p1-host":
                self.assertIn(planned, job["if"])
            else:
                self.assertEqual(job["if"], planned)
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
        import yaml

        jobs = yaml.load(Path(".github/workflows/test.yml").read_text(), Loader=yaml.BaseLoader)["jobs"]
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
        import yaml

        jobs = yaml.load(Path(".github/workflows/test.yml").read_text(), Loader=yaml.BaseLoader)["jobs"]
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
        import subprocess
        import tempfile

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
        import yaml

        jobs = yaml.load(Path(".github/workflows/test.yml").read_text(), Loader=yaml.BaseLoader)["jobs"]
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
        import itertools
        import yaml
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
        from ci_plan import JOBS
        plan_entry = {**{job: "wasi_execution" for job in WASI_JOBS},
                      "gap-suite-build": "gap_suite", "gap-suite-build-instr": "gap_suite",
                      "security-audit__security-audit": "security_audit"}
        for key, members in savers.items():
            for member, _ in members:
                workflow_name, job_id = member.split("/", 1)
                entry = plan_entry.get(job_id, job_id.replace("-", "_"))
                self.assertEqual(workflow_name, "test.yml", f"{member} saves {key} outside the PR workflow")
                self.assertIn("pr", JOBS.get(entry, ()), f"{member} saves {key} but does not run on pull requests")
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
        import yaml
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
        import os
        import shutil
        import subprocess
        import tempfile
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

    def test_actual_pr_gate_rejects_one_skipped_planned_wasi_job(self):
        import os
        from pathlib import Path
        import subprocess
        import yaml
        workflow = yaml.load(Path(".github/workflows/test.yml").read_text(), Loader=yaml.BaseLoader)
        command = workflow["jobs"]["gate"]["steps"][0]["run"]
        for failed in WASI_JOBS:
            with self.subTest(failed=failed):
                needs = {
                    "route": {"result": "success"},
                    "tokio-ban": {"result": "success"},
                    "plan": {"result": "success", "outputs": {"plan": json.dumps({"jobs": {"wasi_execution": True}})}},
                }
                for name in WASI_JOBS:
                    needs[name] = {"result": "skipped" if name == failed else "success"}
                result = subprocess.run(["bash", "-c", command], capture_output=True, text=True,
                    env=dict(os.environ, NEEDS=json.dumps(needs), TIER="pr"))
                self.assertNotEqual(result.returncode, 0, result.stdout + result.stderr)
                self.assertIn(failed, result.stdout)

    def test_actual_pr_gate_rejects_skipped_or_missing_planned_wasi(self):
        import os
        from pathlib import Path
        import subprocess
        import yaml
        workflow = yaml.load(Path(".github/workflows/test.yml").read_text(), Loader=yaml.BaseLoader)
        command = workflow["jobs"]["gate"]["steps"][0]["run"]
        for planned in [True, False]:
            for outcome in ["success", "failure", "cancelled", "skipped", None]:
                with self.subTest(planned=planned, outcome=outcome):
                    needs = {
                        "route": {"result": "success"},
                        "tokio-ban": {"result": "success"},
                        "plan": {"result": "success", "outputs": {"plan": json.dumps({"jobs": {"wasi_execution": planned}})}}
                    }
                    if outcome is not None:
                        for name in WASI_JOBS:
                            needs[name] = {"result": outcome}
                    result = subprocess.run(["bash", "-c", command], capture_output=True, text=True,
                        env=dict(os.environ, NEEDS=json.dumps(needs), TIER="pr"))
                    passes = outcome == "success" or (not planned and outcome in ["skipped", None])
                    self.assertEqual(result.returncode == 0, passes, result.stdout + result.stderr)

    def test_auxiliary_ci_dispatch_does_not_run_core(self):
        result = select("ci", "workflow_dispatch", {"inputs":{"tier":"full"}}, suite="coverage", catalog=CATALOG)
        self.assertEqual(result["run_core"], "false")
        self.assertEqual([k for k, v in json.loads(result["plan"]).items() if k != "module_inputs" and v], ["coverage"])

    def test_weekly_security_is_auxiliary_but_all_includes_core(self):
        weekly = select("ci", "workflow_dispatch", {}, suite="security-audit", catalog=CATALOG)
        self.assertEqual(weekly["run_core"], "false")
        all_run = select("ci", "workflow_dispatch", {}, suite="all", catalog=CATALOG)
        self.assertEqual(all_run["run_core"], "true")

    def test_node_merge_group_runs_only_the_node_guard(self):
        actual = selected("compatibility", "merge_group", {})
        self.assertEqual(set(actual), {"node-compat-matrix"})

    def test_zero_and_false_dispatch_values_are_preserved_by_typed_inputs(self):
        catalog = CATALOG["categories"]
        self.assertEqual(catalog["compatibility"]["dispatch_inputs"]["limit"]["default"], 6)
        self.assertEqual(catalog["compatibility"]["dispatch_inputs"]["strict"]["default"], False)
        self.assertEqual(catalog["integration"]["dispatch_inputs"]["run_e2e"]["default"], "false")
        self.assertEqual(catalog["integration"]["dispatch_inputs"]["run_fuzz"]["default"], "false")
        inputs = select("compatibility", "workflow_dispatch", {}, suite="npm-package-sweep", catalog=CATALOG)
        self.assertEqual(json.loads(inputs["module_inputs"])["npm-package-sweep"],
                         {"packages": "", "limit": 6, "strict": False})
        explicit = select("compatibility", "workflow_dispatch", {"inputs":{"limit":0,"strict":False}}, suite="npm-package-sweep", catalog=CATALOG)
        self.assertEqual(json.loads(explicit["module_inputs"])["npm-package-sweep"]["limit"], 0)
        node_core = select("compatibility", "workflow_dispatch", {"inputs":{"max_per_api":"0"}}, suite="node-core-subset", catalog=CATALOG)
        self.assertEqual(json.loads(node_core["module_inputs"])["node-core-subset"]["max_per_api"], "0")

    def test_documentation_router_only_starts_for_its_own_schedules(self):
        import yaml
        docs = CATALOG["categories"]["documentation"]
        path = Path(".github/workflows") / docs["entrypoint"]
        workflow = yaml.load(path.read_text(), Loader=yaml.BaseLoader)
        crons = {row["cron"] for module in docs["modules"]
                 for row in module["original_events"].get("schedule", [])}
        allowed = " || ".join(f"github.event.schedule == '{cron}'" for cron in sorted(crons))
        self.assertEqual(workflow["jobs"][docs["route_job"]]["if"],
                         "github.event_name != 'workflow_run' && "
                         f"(github.event_name != 'schedule' || {allowed})")

    def test_documentation_default_does_not_deploy(self):
        self.assertEqual(selected('documentation', 'workflow_dispatch', {}), [])
        self.assertEqual(selected("documentation", "workflow_dispatch", {}, suite="docs-check"), ["docs-check"])
        self.assertEqual(selected("documentation", "workflow_dispatch", {}, suite="docs"), ["docs"])
        with self.assertRaises(ValueError):
            selected('documentation', 'workflow_dispatch', {}, suite='all')

    def test_shared_parent_dispatch_selects_only_requested_suite_or_category(self):
        keys = CATALOG['entrypoints']['compiler-runtime.yml']['categories']
        for owner in keys:
            owned = [module['id'] for module in CATALOG['categories'][owner]['modules']]
            for requested in [owner, *owned]:
                for category in keys:
                    with self.subTest(requested=requested, category=category):
                        expected = owned if requested == owner else [requested]
                        self.assertEqual(selected(category, 'workflow_dispatch', {}, suite=requested),
                                         expected if category == owner else [])
        for category in keys:
            self.assertEqual(selected(category, 'workflow_dispatch', {}, suite='all'),
                             [module['id'] for module in CATALOG['categories'][category]['modules']])

    def test_extended_scheduled_routers_match_their_catalog(self):
        import yaml
        parent = "compiler-runtime.yml"
        workflow = yaml.load(Path(".github/workflows", parent).read_text(), Loader=yaml.BaseLoader)
        for key in CATALOG["entrypoints"][parent]["categories"]:
            category = CATALOG["categories"][key]
            route = category["route_job"]
            guard = workflow["jobs"][route].get("if", "")
            if route == "route":
                # The primary router must still reject an unknown schedule.
                self.assertNotIn("schedule", guard)
                continue
            crons = {row["cron"] for module in category["modules"]
                     for row in module["original_events"].get("schedule", [])}
            allowed = " || ".join(f"github.event.schedule == '{cron}'" for cron in sorted(crons))
            self.assertIn(f"(github.event_name != 'schedule' || {allowed})", guard.split(" && "), route)

    def test_shared_parent_schedules_allow_inactive_sibling_routes(self):
        for parent in CATALOG['entrypoints'].values():
            for owner in parent['categories']:
                for module in CATALOG['categories'][owner]['modules']:
                    for row in module['original_events'].get('schedule', []):
                        for category in parent['categories']:
                            expected = [m['id'] for m in CATALOG['categories'][category]['modules']
                                        if row in m['original_events'].get('schedule', [])]
                            with self.subTest(category=category, cron=row['cron']):
                                self.assertEqual(selected(category, 'schedule', {'schedule':row['cron']}), expected)

    def test_repository_dispatch_preserves_live_task_boundaries(self):
        for suite in ('validate', 'delete-retired-runs', 'gate-freshness'):
            self.assertEqual(selected('documentation', 'workflow_dispatch', {}, suite=suite), [])
        for suite in ('docs-check', 'docs'):
            result = select('maintenance', 'workflow_dispatch', {}, ref='refs/tags/v1.2.3', suite=suite)
            self.assertEqual(result['selection'], '')
            self.assertEqual(result['validate'], 'false')

    def test_documentation_push_does_not_start_retired_run_cleanup(self):
        for paths, want in [(['docs/src/index.md'], 'false'),
                            (['.github/workflows/maintenance.yml'], 'true'),
                            (['scripts/ci/delete_retired_workflow_runs.py'], 'true')]:
            result = select('maintenance', 'push', {'ref':'refs/heads/main'}, changed_paths=paths)
            self.assertEqual(result['cleanup'], want)
        self.assertEqual(select('maintenance', 'push', {'ref':'refs/tags/v1.2.3'},
                                ref='refs/tags/v1.2.3')['cleanup'], 'false')

    def test_manual_all_forwards_original_module_defaults(self):
        compat=select("compatibility","workflow_dispatch",{},suite="all",catalog=CATALOG)
        values=json.loads(compat["module_inputs"])
        self.assertEqual(values["node-core-subset"],{"apis":"","max_per_api":"25"})
        self.assertEqual(values["npm-package-sweep"],{"packages":"","limit":6,"strict":False})
        integration=select("integration","workflow_dispatch",{},suite="all",catalog=CATALOG)
        iv=json.loads(integration["module_inputs"])
        self.assertEqual(iv["container-tests"],{"run_e2e":"false","run_fuzz":"false"})

    def test_release_tag_routes_select_only_original_category_subjects(self):
        event = {"ref": "refs/tags/v0.5.1657"}
        actual = selected("performance", "push", event, "refs/tags/v0.5.1657")
        self.assertEqual(set(actual), {"benchmark", "tak-performance", "tls-budget"})
        self.assertEqual(selected("performance", "release", {"action": "published"}), ["benchmark"])
        # An explicitly selected benchmark rider does not implicitly start
        # siblings; direct v* tags still preserve each source workflow's rule.
        dispatched = select("performance", "workflow_dispatch", {},
                            suite="benchmark", catalog=CATALOG)
        self.assertEqual([k for k, v in json.loads(dispatched["plan"]).items() if k != "module_inputs" and v], ["benchmark"])
        hono = selected("release-hono-server", "push", {"ref": "refs/tags/hono-server-v1.2.3"},
                        "refs/tags/hono-server-v1.2.3")
        self.assertEqual(hono, ["release-hono-server"])
        native = selected("release-native", "push", {"ref": "refs/tags/perry-native-v1.2.3"},
                          "refs/tags/perry-native-v1.2.3")
        self.assertEqual(native, ["release-native"])

    def test_pr_paths_route_only_relevant_modules(self):
        event = {"action": "opened", "pull_request": {"base": {"ref": "main"}}}
        self.assertEqual(selected("documentation", "pull_request", event, paths=["README.md"]), ["docs-check"])
        for path in ("types/perry/container/index.ts", "types/perry/compose/index.ts",
                     "types/perry/workloads/index.ts"):
            with self.subTest(path=path):
                self.assertEqual(set(selected("integration", "pull_request", event, paths=[path])),
                                 {"container-tests"})
                labelled={"action":"opened","pull_request":{"base":{"ref":"main"},"labels":[{"name":"run-extended-tests"}]}}
                self.assertEqual(set(selected("integration","pull_request",labelled,paths=[path])),
                                 {"container-tests","auto-opt-app-patterns"})

    def test_maintenance_dispatch_defaults_to_offline_validation(self):
        result = select("maintenance", "workflow_dispatch", {}, suite="validate", catalog=CATALOG)
        self.assertEqual(result["selection"], "")
        self.assertEqual(result["run_core"], "false")
        self.assertTrue(CATALOG["categories"]["maintenance"]["dispatch_inputs"]["apply"]["default"] is False)
        with self.assertRaisesRegex(ValueError, "unknown Maintenance"):
            select("maintenance", "workflow_dispatch", {}, suite="all", catalog=CATALOG)

    def test_retired_run_cleanup_dispatch_selects_no_unrelated_suite(self):
        result = select("maintenance", "workflow_dispatch", {}, suite="delete-retired-runs", catalog=CATALOG)
        self.assertEqual(result["selection"], "")
        self.assertFalse(any(json.loads(result["plan"]).values()))
        with self.assertRaisesRegex(ValueError, "only from main"):
            select("maintenance", "workflow_dispatch", {}, ref="refs/heads/topic",
                   suite="delete-retired-runs", catalog=CATALOG)

    def test_maintenance_workflow_run_accepts_only_trusted_upstream_runs(self):
        def event(name, branch="main", trigger="schedule"):
            return {"workflow_run":{"name":name,"head_branch":branch,"event":trigger}}
        self.assertEqual(selected("maintenance","workflow_run",event("GC")),["gate-failure-watch"])
        self.assertEqual(selected("maintenance","workflow_run",event("Extended Tests")),["gate-failure-watch"])
        self.assertEqual(selected("maintenance","workflow_run",event("GC","fork","pull_request")),[])
        self.assertEqual(selected("maintenance","workflow_run",event("GC","topic","workflow_dispatch")),[])
        self.assertEqual(selected("maintenance","workflow_run",event("Maintenance")),[])
        self.assertEqual(selected("maintenance","workflow_run",event("Repository")),[])

    def test_monitor_subject_job_contracts_include_strict_fanins(self):
        by_file={m['file']:m for c in CATALOG['categories'].values() for m in c['modules']}
        self.assertEqual(set(by_file['gc-root-dominance.yml']['required_jobs']),{'gc-root-dominance','gc-root-dominance-statepoints'})
        self.assertEqual(by_file['gc-native-roots.yml']['required_jobs'],['gc-native-roots-complete'])
        self.assertIn('config-scans',by_file['security-audit.yml']['required_jobs'])

    def test_push_payload_paths_are_complete_or_fail_open(self):
        from actions_plan import _push_paths
        self.assertEqual(_push_paths({"size": 1, "commits": [{"added": [".github/x.yml"]}]}), [".github/x.yml"])
        self.assertIsNone(_push_paths({"size": 2, "commits": [{"modified": ["x"]}]}))


if __name__ == "__main__":
    unittest.main()
