"""Which jobs a run executes: the routes of ci_plan.py, and that the workflows follow them."""

from __future__ import annotations

import json
import os
import subprocess
import sys
import unittest
from pathlib import Path

import yaml

ROOT = Path(__file__).resolve().parents[3]
sys.path.insert(0, str(ROOT / "scripts/ci"))

import ci_plan
from ci_plan import CHANGES, JOBS, SUITES, plan

WORKFLOWS = {name: yaml.load((ROOT / ".github/workflows" / name).read_text(encoding="utf-8"), Loader=yaml.BaseLoader)
             for name in sorted({suite.workflow for suite in SUITES.values()})}
CORE = WORKFLOWS["test.yml"]["jobs"]

BUILDS = ["gap-suite-build", "gap-suite-build-instr"]
WEB = ["wasi-execution-p1", "web-runtime-browser", "web-doc-examples"]
SECURITY = ["security-audit", "security-audit-soak", "security-audit-config"]
RUST = ["check", "clippy", "warnings"]
EXPECTED = {
    "README": ["docs"],
    "docs page": ["docs"],
    "parity case": ["parity-scoped", *BUILDS],
    "perry-runtime": [*RUST, "windows-check", "cargo-test", *BUILDS, "gap-suite", "gc-stress",
                      "gc-call-effects-linux", *WEB, "apple-ui-check"],
    "perry-codegen": [*RUST, "cargo-test", "e2e-scoped", *BUILDS, "gap-suite", "gc-stress", *WEB],
    "perry-ui-android": ["ui-check"],
    "perry-ext-zlib": [*RUST, "windows-check", "cargo-test", "parity-scoped", *BUILDS],
    "Cargo.lock": [*SECURITY, *RUST, "windows-check", *BUILDS, "gap-suite", "gc-stress",
                   "gc-call-effects-linux", *WEB, "apple-ui-check"],
    "gc.yml": ["zizmor", *SECURITY],
    "benchmark": [],
}


def on_pr(*changed, labels=()):
    return plan(event="pull_request", changed=list(changed), labels=list(labels))["jobs"]


class RouteTests(unittest.TestCase):
    def test_ten_typical_changes(self):
        for name, path in CHANGES.items():
            with self.subTest(change=name):
                self.assertTrue((ROOT / path).exists(), path)
                self.assertCountEqual(on_pr(path), ["lint", *EXPECTED[name]])

    def test_what_nobody_knows_runs_everything_that_builds(self):
        self.assertEqual(set(on_pr()), {name for name, job in JOBS.items() if "pr" in job.tiers})
        for path in ("new-folder/file", "crates/unknown/x", "rust-toolchain.toml", ".github/workflows/test.yml"):
            with self.subTest(path=path):
                jobs = on_pr(path)
                self.assertTrue({name for name, job in JOBS.items() if "pr" in job.tiers and job.crates} <= set(jobs))
                self.assertIn("cargo-test", jobs)
                self.assertIn("gap-suite", jobs)

    def test_one_change_does_not_hide_another(self):
        self.assertCountEqual(on_pr("README.md", "Cargo.lock"), {*on_pr("README.md"), *on_pr("Cargo.lock")})

    def test_unit_tests_follow_the_crate_graph(self):
        def tested(path):
            legs = plan(event="pull_request", changed=[path])["cargo_test"]["legs"]
            return {name for leg in legs for name in leg["packages"].split()}
        self.assertTrue({"perry-codegen", "perry"} <= tested("crates/perry-codegen/src/lib.rs"))
        self.assertTrue({"perry-runtime", "perry-stdlib", "perry"} <= tested("crates/perry-runtime/src/gc/mod.rs"))
        self.assertNotIn("perry-codegen", tested("crates/perry-ext-zlib/src/lib.rs"))
        self.assertEqual(tested("crates/perry/tests/cli_smoke.rs"), set())

    def test_a_file_that_unit_tests_read_runs_them(self):
        for path, package in (
            ("crates/perry-ext-http/tests/fixtures/ca2-cert.pem.b64", "perry-ext-http"),
            ("crates/perry-codegen/tests/fixtures/wasm-eh-glob-620.ll", "perry-codegen"),
            ("crates/perry-tls-session/tests/test-cert.pem", "perry-stdlib"),
            ("tests/parity/language/array/gc/derived-push-loop.ts", "perry-codegen"),
            ("tests/parity/language/array/array-accessor-call-order.ts", "perry-wpfacts"),  # by concat!
            ("tests/fixtures/programs/fixtures/zlib-bomb-100mb.gz", "perry-ext-zlib"),
        ):
            with self.subTest(path=path):
                self.assertTrue((ROOT / path).is_file())
                result = plan(event="pull_request", changed=[path])
                self.assertIn("cargo-test", result["jobs"])
                self.assertIn(package, " ".join(leg["packages"] for leg in result["cargo_test"]["legs"]).split())

    def test_program_jobs_have_their_builds(self):
        for tier in ci_plan.TIERS:
            jobs = plan(event="workflow_dispatch", suite="core", tier=tier)["jobs"]
            self.assertTrue(set(BUILDS) <= set(jobs), tier)
        for user in ci_plan.BUILD_USERS:
            self.assertIn("gap-suite-build", CORE[user]["needs"], user)

    def test_tiers(self):
        def tier(event, **kwargs):
            return plan(event=event, **kwargs)["tier"]
        self.assertEqual(tier("pull_request", changed=["README.md"]), "pr")
        self.assertEqual(tier("pull_request", changed=["README.md"], labels=[ci_plan.EXTENDED]), "full")
        self.assertEqual(tier("push"), "sweep")
        self.assertEqual(tier("push", ref="refs/tags/v1.2.3"), "full")
        self.assertEqual(tier("schedule", schedule=ci_plan.SWEEP_CRON), "sweep")
        self.assertEqual(tier("schedule", schedule=ci_plan.NIGHTLY_CRON), "full")
        self.assertEqual(tier("workflow_dispatch", tier="full"), "full")
        full = plan(event="schedule", schedule=ci_plan.NIGHTLY_CRON)["jobs"]
        self.assertEqual(set(full), {name for name, job in JOBS.items() if "full" in job.tiers})

    def test_a_release_runs_what_it_ran(self):
        # release-packages.yml dispatches these on the tag.
        full = plan(event="workflow_dispatch", ref="refs/tags/v1.2.3", suite="core", tier="full")
        self.assertEqual(set(full["jobs"]), {name for name, job in JOBS.items() if "full" in job.tiers})
        for suite in ("simctl-tests", "benchmark", "container-tests"):
            self.assertEqual(plan("compiler-runtime.yml", event="workflow_dispatch", ref="refs/tags/v1.2.3",
                                  suite=suite)["jobs"], [suite])
        self.assertEqual(plan("maintenance.yml", event="workflow_dispatch", ref="refs/tags/v1.2.3", suite="docs")["jobs"], ["docs"])
        self.assertEqual(plan("compiler-runtime.yml", event="release")["jobs"], ["benchmark"])
        self.assertEqual(len(plan("gc.yml", event="push", ref="refs/tags/v1.2.3")["jobs"]), 6)

    def test_suites_on_a_pull_request_need_their_label(self):
        code = ["crates/perry-runtime/src/gc/mod.rs"]
        for workflow in ("gc.yml", "compiler-runtime.yml"):
            self.assertEqual(plan(workflow, event="pull_request", changed=code)["jobs"], [])
            self.assertTrue(plan(workflow, event="pull_request", changed=code, labels=[ci_plan.EXTENDED])["jobs"])
        self.assertEqual(plan("compiler-runtime.yml", event="pull_request", changed=code,
                              labels=[ci_plan.CC_PARITY])["jobs"], ["cc-parity"])
        self.assertEqual(plan("gc.yml", event="pull_request", changed=["README.md"], labels=[ci_plan.EXTENDED])["jobs"], [])

    def test_dispatches_that_must_not_run(self):
        for suite in ("gate-freshness", "delete-retired-runs"):
            self.assertEqual(plan("maintenance.yml", event="workflow_dispatch", suite=suite)["jobs"], [suite])
            with self.assertRaisesRegex(SystemExit, "only from main"):
                plan("maintenance.yml", event="workflow_dispatch", ref="refs/heads/topic", suite=suite)
        with self.assertRaisesRegex(SystemExit, "no suite"):
            plan("gc.yml", event="workflow_dispatch", suite="typo")
        for workflow in WORKFLOWS:
            with self.assertRaisesRegex(SystemExit, "cron"):
                plan(workflow, event="schedule", schedule="1 1 1 1 1")


class WorkflowTests(unittest.TestCase):
    def test_every_job_asks_the_plan(self):
        for workflow, content in WORKFLOWS.items():
            known = {name for name, suite in SUITES.items() if suite.workflow == workflow}
            known |= set(JOBS) if workflow == "test.yml" else set()
            for job_id, job in content["jobs"].items():
                if job_id in ("plan", "gate"):
                    continue
                with self.subTest(workflow=workflow, job=job_id):
                    owners = [name for name in known if f"'{name}'" in job.get("if", "")]
                    self.assertTrue(owners, job.get("if"))
                    self.assertIn("plan", job["needs"])
                    if job_id in known:
                        self.assertIn(job_id, owners)
            self.assertEqual(known - set(content["jobs"]), set(), workflow)

    def test_the_gate_waits_for_every_job_of_the_plan(self):
        self.assertEqual(set(CORE["gate"]["needs"]) - {"plan"}, set(JOBS) - {"test262"})
        for text in ("pr-gate", "full-suite-gate", "main-gate"):
            self.assertIn(text, CORE["gate"]["name"])
        self.assertIn("always()", CORE["gate"]["if"])
        self.assertFalse([name for name, job in CORE.items() if name in JOBS and "continue-on-error" in job])

    def test_the_gate_rejects_a_planned_job_that_did_not_pass(self):
        script = CORE["gate"]["steps"][0]["run"]

        def passes(plan_result="success", jobs=("lint", "check"), **results):
            needs = {"plan": {"result": plan_result, "outputs": {"jobs": json.dumps(jobs)} if jobs is not None else {}}}
            needs |= {name: {"result": result} for name, result in results.items()}
            run = subprocess.run(["bash", "-c", script], env={**os.environ, "NEEDS": json.dumps(needs)},
                                 capture_output=True, text=True)
            return run.returncode == 0

        self.assertTrue(passes(lint="success", check="success", docs="skipped"))
        for result in ("failure", "cancelled", "skipped"):
            self.assertFalse(passes(lint="success", check=result), result)
        for result in ("failure", "cancelled"):
            self.assertFalse(passes(lint="success", check="success", docs=result), result)
        self.assertFalse(passes("failure", None, lint="skipped", check="skipped"))

    def test_crons_and_dispatch_options_match_the_plan(self):
        for workflow, content in WORKFLOWS.items():
            with self.subTest(workflow=workflow):
                own = {name: suite for name, suite in SUITES.items() if suite.workflow == workflow}
                crons = {suite.cron for suite in own.values() if suite.cron}
                options = {name for name, suite in own.items() if suite.event != "workflow_run"}
                if workflow == "test.yml":
                    crons |= {ci_plan.NIGHTLY_CRON, ci_plan.SWEEP_CRON}
                    options |= {"core", "all", "security-audit", "zizmor"}
                elif workflow != "maintenance.yml":
                    options.add("all")
                self.assertEqual({row["cron"] for row in content["on"]["schedule"]}, crons)
                self.assertEqual(set(content["on"]["workflow_dispatch"]["inputs"]["suite"]["options"]), options)

    def test_the_perry_suites_fill_their_shards(self):
        subprocess.run([sys.executable, "scripts/ci/ci_cargo_test_shard.py", "--package", "perry", "--validate",
                        "--total-shards", str(ci_plan.PERRY_INTEGRATION_SHARDS)], check=True, cwd=ROOT, capture_output=True)

    def test_the_documented_table_is_current(self):
        page = (ROOT / "docs/src/testing/ci-tiers.md").read_text(encoding="utf-8")
        self.assertIn(ci_plan.table(), page, "paste the output of `ci_plan.py --table`")


if __name__ == "__main__":
    unittest.main()
