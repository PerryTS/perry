#!/usr/bin/env python3
"""Decide which CI jobs a run of `.github/workflows/test.yml` executes.

WHY THIS EXISTS
---------------
`test.yml` used to answer "does job X run in this event?" with a different
`if:` on each of 25 jobs — event names, labels, refs and a dispatch input, all
spelled slightly differently. Two required contexts (`parity`, `compile-smoke`)
never ran on a pull request at all, a third (`conformance-smoke-complete`) had
been red on `main` for days, and every PR fanned out to 48 jobs against an
org-wide cap of 20 concurrent runners. Measured 2026-08-16: 0 of 66 PR runs of
`Tests` reached a conclusion; the last 12 merges all bypassed branch protection
with `lint`/`cargo-test` still queued.

This script is the ONE place that policy lives. The workflow's `plan` job runs
it and every other job is `needs: plan` + `if: fromJSON(plan).jobs.<name>`. The
policy is therefore testable (`--self-test`) and printable (`--table`), and a
change to "what gates a PR" is a diff to this file, not an archaeology of
`if:` blocks.

THE THREE TIERS
---------------
  pr     every pull_request push. Small, fast, deterministic. Everything in it
         must be green on `main`, because its fan-in (`pr-gate`) is the ONLY
         required status context. Budget: <= ~12 jobs, <= ~30 min wall.
  sweep  every push to `main`, coalesced (at most one running + one pending, so
         a burst of merges is tested at its tip). The PR tier unscoped, plus the
         medium-weight jobs that do not fit the PR budget (Windows builds,
         compiler-output gates, the full GC x repsel matrix, ...). Perry's
         large integration inventory stays in the nightly/release full tier;
         PR diffs still run their selected integration suites via e2e-scoped.
  full   nightly, release tags, `workflow_dispatch` (the release pipeline's
         `await-tests` dispatches this and waits for the `full-suite-gate` job),
         and PRs carrying the `run-extended-tests` label. The sweep plus the
         slow/opt-in suites (parity in auto-optimize mode, compile-smoke,
         doc-tests, package smokes).

PR SCOPE
--------
Within the `pr` tier the changed-file list further narrows the plan:
  docs-only  -> lint only (fmt/markdown/audits still run; nothing compiles)
  core       -> anything that can change the compiler, runtime, or the tests
                themselves; runs the whole PR tier
  deps       -> a lockfile / manifest / policy change; additionally runs the
                security-audit workflow (cargo-audit, cargo-deny, soak gate,
                agent + skills scans)

A job that is OFF in the plan is `skipped` in Actions. A skipped job counts as
satisfied for a required status check, and `pr-gate` (the fan-in) checks
`needs.plan.result == 'success'` explicitly, so a broken plan step fails the PR
instead of silently skipping everything.

Usage:
  scripts/ci/ci_plan.py --event pull_request --ref refs/pull/1/merge \
      --changed-files files.txt [--labels a,b]        # -> JSON on stdout
  scripts/ci/ci_plan.py --event push --ref refs/heads/main
  scripts/ci/ci_plan.py --event workflow_dispatch --ref refs/heads/x --tier full
  scripts/ci/ci_plan.py --table                          # markdown tier table
  scripts/ci/ci_plan.py --self-test
When GITHUB_OUTPUT is set the JSON is also written there as `plan=<json>`.
"""

from __future__ import annotations

import argparse
import fnmatch
import json
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import test_owners  # noqa: E402

# ---------------------------------------------------------------------------
# Jobs, in workflow order. Each entry: (job id in test.yml, tiers it runs in).
# `pr` here means "runs in the PR tier when the PR is in `core` scope";
# `lint` is the one job that also runs for docs-only PRs (see plan()).
# ---------------------------------------------------------------------------
JOBS: dict[str, tuple[str, ...]] = {
    "lint": ("pr", "sweep", "full"),
    "check": ("pr", "sweep", "full"),
    "warnings": ("pr", "sweep", "full"),
    "cargo_test": ("pr", "sweep", "full"),
    "cargo_test_perry": ("full",),
    "gap_suite": ("pr", "sweep", "full"),
    "wasi_execution": ("pr", "sweep", "full"),
    # tests/web-runtime/ in real browsers, on wasi-execution-p1's build. The gate
    # requires it whenever the plan selects it.
    "web_runtime_browser": ("pr", "sweep", "full"),
    # Every docs example whose banner lists `web`, compiled with the same kit
    # (tests/web-doc-examples/). Required by the gate whenever the plan selects it.
    "web_doc_examples": ("pr", "sweep", "full"),
    # The GC call-effects sidecars of freshly built runtime archives, the
    # analyzer's rule checks and the pinned facts (scripts/gc_call_effects):
    # Linux reuses gap-suite-build's archives; macOS aarch64 and Windows
    # build their own (RFC deferred collection: all three).
    "gc_call_effects": ("pr", "sweep", "full"),
    "gc_stress": ("pr", "sweep", "full"),
    "e2e_scoped": ("pr",),  # scoped to the PR's diff; meaningless without one
    # The subjects the PR's diff owns (scripts/ci/test_owners.py), auto mode.
    "parity_scoped": ("pr",),
    "security_audit": ("pr", "sweep", "full"),  # pr: only when `deps` changed
    # `cargo check` of the UIKit backends on their simulator targets; no other
    # job builds tvOS, visionOS or watchOS. pr: only when `apple_ui` changed.
    "apple_ui_check": ("pr", "sweep", "full"),
    "windows_build": ("sweep", "full"),
    "windows_arm64_build": ("sweep", "full"),
    "compiler_output_regression": ("sweep", "full"),
    "repsel_census": ("sweep", "full"),
    "harmonyos_smoke": ("sweep", "full"),
    "binary_size": ("full",),  # ELF/Mach-O link absence + macOS linked-size budget; full-tier required gate
    # Every program case, in auto-optimize mode.
    "parity": ("full",),
    "test262": ("full",),
    "compile_smoke": ("full",),
    "native_abi_evidence_packet": ("full",),
    "drizzle_mysql_smoke": ("full",),
    "ink_link_smoke": ("full",),
    "effect_basic_smoke": ("full",),
    "doc_tests": ("full",),
}

TIERS = ("pr", "sweep", "full")

# The gap suite: program cases in `fast` mode (parity.py against one prebuilt
# release compiler + runtime archives; ~1.5 s/test), selected by folder. A PR
# runs scripts/ci/test_owners.py's compiler folders when its diff reaches every
# program, and nothing otherwise; `parity-scoped` runs the subjects it owns. The
# auto-optimize coverage of every case is the full tier's `parity` job.
# Twelve shards: a sixth of these folders exhausted the job's 110 minutes.
GAP_SHARDS = 12
GAP_FOLDERS = ("language", "typescript", "perry", "npm")

# Parity: full tier only, every case through
# `parity.py run --suite all --mode auto`, one verdict per shard.
# 16: ~7,930 cases, ~496 per shard, ~170 of them serial. The old serial job ran
# ~95-135 cases per shard-hour, so (326/4 workers + 170)/100 ~= 2.5 h per shard
# at worst, inside the 300-minute timeout.
PARITY_SHARDS = 16

# test262: full tier only. The full corpus (~53k cases, judged by Perry alone)
# is ~1.1 CPU-s per case, so sixteen 4-core shards run about an hour each after
# the build. `test262-aggregate` (not in JOBS: it keys off `jobs.test262`)
# merges the shard reports and ratchets them against
# tests/compat/test262/baseline.json.
TEST262_SHARDS = 16

# The growing `perry` integration inventory cannot finish serially inside
# cargo-test's 180-minute release bound (#8914). Eight round-robin shards put
# the observed low-cache workload below 90 minutes while fitting alongside the
# gap workers in the org's 20-runner pool. The regular
# `cargo-test` job still covers the perry bin/unit target and every other
# package; this matrix owns only `perry` integration targets.
PERRY_INTEGRATION_SHARDS = 8

# GC x representation-selection matrix. The PR subset remains one bounded job;
# sweep/full runs retain every corpus file and every arm but partition the 80
# files four ways. The previous single runner spent its remaining 78 minutes
# compiling 80 files across ten compile environments and never reached a
# verdict (#8915). Four stable round-robin slices leave ample room below the
# 90-minute release bound without consuming the org's full 20-runner pool.
GC_STRESS_SHARDS = {"pr": 1, "sweep": 4, "full": 4}

EXTENDED_LABEL = "run-extended-tests"

# The nightly (full-tier) cron in test.yml `on.schedule`. Any OTHER cron firing
# the workflow is the two-hourly sweep backstop. Keep in lockstep with the
# workflow; the self-test asserts both mappings.
NIGHTLY_CRON = "0 4 * * *"

# ---------------------------------------------------------------------------
# PR scope classification.
# ---------------------------------------------------------------------------
# Paths that cannot change the compiler, the runtime, or any test outcome.
# A PR touching ONLY these is docs-only. Anchored globs; `**` crosses `/`.
NON_CORE_GLOBS = (
    "docs/**",
    "*.md",
    "**/*.md",
    "LICENSE*",
    ".gitignore",
    ".gitattributes",
    ".editorconfig",
    "benchmarks/**",
    "homebrew/**",
    "packaging/**",
    "npm/**",
    ".claude/**",
    "skills/**",
    ".github/**",  # re-included below: the gate's own file and shared actions
    "tests/compat/**",  # node-core corpus, driven by its own scheduled workflow
    "web/**",
    "www/**",
)
# Exceptions to NON_CORE_GLOBS: these ARE core even though the glob above
# would exclude them.
CORE_OVERRIDES = (
    ".github/workflows/test.yml",
    ".github/workflows/security-audit.yml",
    "scripts/ci/actions_catalog.json",
    "scripts/ci/actions_plan.py",
    "scripts/ci/check_actions_topology.py",
    "tests/tooling/infrastructure/test_actions_plan.py",
    "scripts/release/release_gate_runs.py",
    "tests/tooling/infrastructure/test_release_gate_runs.py",
    ".github/actions/**",
    "docs/api/**",  # generated API docs are checked for drift by `check`
    "docs/src/api/**",
    "docs/examples/**",  # programs the web-doc-examples job and doc-tests compile
    "AGENTS.md",  # lint's doc-claim audits read it
)

# A change here can alter the dependency graph or the supply-chain policy,
# so the security-audit workflow (cargo-audit / cargo-deny / soak gate /
# agent + skills scans) joins the PR tier.
DEPS_GLOBS = (
    "Cargo.lock",
    "Cargo.toml",
    "**/Cargo.toml",
    "deny.toml",
    "rust-toolchain",
    "rust-toolchain.toml",
    "package.json",
    "package-lock.json",
    ".npmrc",
    "external-tools.json",
    ".github/dependabot.yml",
    ".github/workflows/security-audit.yml",
    "scripts/deps/soak/**",
    "npm/**",
    ".claude/**",
    "skills/**",
)


UIKIT_CRATES = ("perry-ui-ios", "perry-ui-tvos", "perry-ui-visionos", "perry-ui-watchos")
REPO = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))


def _workspace_closure(roots: tuple[str, ...]) -> list[str]:
    """The repo-relative crate dirs `roots` (under `crates/`) build from,
    following path dependencies (direct, target-specific, build and
    `workspace = true`) but not dev ones, which `cargo check` of a library
    does not compile."""
    import tomllib

    with open(os.path.join(REPO, "Cargo.toml"), "rb") as f:
        ws_deps = tomllib.load(f).get("workspace", {}).get("dependencies", {})
    seen: set[str] = set()
    todo = [f"crates/{r}" for r in roots]
    while todo:
        crate = todo.pop()
        if crate in seen:
            continue
        seen.add(crate)
        with open(os.path.join(REPO, crate, "Cargo.toml"), "rb") as f:
            manifest = tomllib.load(f)
        tables = [manifest.get("dependencies", {}), manifest.get("build-dependencies", {})]
        for target in manifest.get("target", {}).values():
            tables += [target.get("dependencies", {}), target.get("build-dependencies", {})]
        for table in tables:
            for dep, spec in table.items():
                base = crate
                if isinstance(spec, dict) and spec.get("workspace"):
                    spec, base = ws_deps.get(spec.get("package", dep), {}), "."
                if isinstance(spec, dict) and "path" in spec:
                    todo.append(os.path.normpath(os.path.join(base, spec["path"])))
    return sorted(seen)


# What the UIKit backends compile from: their workspace dependency closure, the
# toolchain, and the job's own definition.
APPLE_UI_GLOBS = tuple(f"{c}/**" for c in _workspace_closure(UIKIT_CRATES)) + (
    "Cargo.lock",
    "Cargo.toml",
    ".cargo/config.toml",
    "rust-toolchain.toml",
    ".github/workflows/test.yml",
)


def _match(path: str, globs: tuple[str, ...]) -> bool:
    # fnmatch's `*` matches `/` too, so `docs/**` covers every depth and
    # `*.md` already matches `crates/x/README.md`; the `**/` spellings are
    # kept for readers used to gitignore semantics.
    return any(fnmatch.fnmatchcase(path, g) for g in globs)


def is_core(path: str) -> bool:
    if _match(path, CORE_OVERRIDES):
        return True
    return not _match(path, NON_CORE_GLOBS)


def classify(changed: list[str]) -> dict[str, bool]:
    changed = [p.strip() for p in changed if p.strip()]
    core = any(is_core(p) for p in changed)
    deps = any(_match(p, DEPS_GLOBS) for p in changed)
    apple_ui = any(_match(p, APPLE_UI_GLOBS) for p in changed)
    return {
        "docs_only": bool(changed) and not core,
        "core": core,
        "deps": deps,
        "apple_ui": apple_ui,
        # An empty list means the file listing failed or the PR is empty.
        # Treat it as core: silently skipping the whole tier is the failure
        # mode this file exists to prevent.
        "unknown": not changed,
    }


# ---------------------------------------------------------------------------
# Tier derivation.
# ---------------------------------------------------------------------------
def derive_tier(
    event: str,
    ref: str,
    labels: list[str],
    tier_input: str | None,
    schedule: str | None = None,
) -> str:
    if event == "pull_request":
        return "full" if EXTENDED_LABEL in labels else "pr"
    if event == "push":
        if ref == "refs/heads/main":
            return "sweep"
        if ref.startswith("refs/tags/"):
            return "full"
        # A push to any other branch does not trigger the workflow (see
        # `on.push.branches`), but be explicit if one ever does.
        return "sweep"
    if event == "schedule":
        # Two crons fire this workflow. The nightly is the full tier; the
        # two-hourly is the SWEEP BACKSTOP: the push-triggered sweep uses one
        # constant concurrency group (1 running + 1 pending, newest replaces
        # pending), and measured 2026-08-16..18 NO push sweep ever reached a
        # runner -- merges landed faster than pending->running could happen,
        # even with an idle queue. The cron string is passed via --schedule.
        if schedule and schedule != NIGHTLY_CRON:
            return "sweep"
        return "full"
    if event == "workflow_dispatch":
        return tier_input or "full"
    raise SystemExit(f"ci_plan: unsupported event {event!r}")


def plan(
    event: str,
    ref: str,
    labels: list[str] | None = None,
    changed: list[str] | None = None,
    tier_input: str | None = None,
    schedule: str | None = None,
) -> dict:
    labels = labels or []
    tier = derive_tier(event, ref, labels, tier_input, schedule)
    if event == "pull_request":
        scope = classify(changed or [])
        if scope["unknown"]:
            scope["core"] = True
            scope["apple_ui"] = True
    else:
        scope = {"docs_only": False, "core": True, "deps": True, "apple_ui": True, "unknown": False}

    jobs: dict[str, bool] = {}
    for job, tiers in JOBS.items():
        on = tier in tiers
        if tier == "pr":
            if job == "lint":
                on = True
            elif job == "security_audit":
                on = scope["deps"]
            elif job == "apple_ui_check":
                on = scope["apple_ui"] and scope["core"]
            else:
                on = on and scope["core"]
        if job in ("e2e_scoped", "parity_scoped"):
            # Reads the PR's complete file list via ci_pr_files.py; no PR on a
            # `workflow_dispatch --tier pr`, so the job would fail on a
            # missing PR number rather than skip.
            on = on and event == "pull_request"
        jobs[job] = on

    if tier == "pr" and event == "pull_request" and not scope["unknown"]:
        gap_selectors = test_owners.compiler_selectors(changed or [])
    else:
        gap_selectors = list(GAP_FOLDERS)
    gap = {
        "total": GAP_SHARDS,
        "shards": list(range(1, GAP_SHARDS + 1)),
        "selectors": " ".join(gap_selectors),
        # Apart from jobs.gap_suite: gc-stress and gc-call-effects link the
        # builds that flag turns on, whatever the diff selects.
        "run": jobs["gap_suite"] and bool(gap_selectors),
    }
    gc_stress_total = GC_STRESS_SHARDS[tier]

    return {
        "tier": tier,
        "event": event,
        "scope": scope,
        "jobs": jobs,
        "gap": gap,
        "parity": {"total": PARITY_SHARDS, "shards": list(range(1, PARITY_SHARDS + 1))},
        "test262": {"total": TEST262_SHARDS, "shards": list(range(TEST262_SHARDS))},
        # cargo-test: the ordinary PR tier scopes to the diff via
        # ci_test_scope.py (`--lib --bins` of the affected crates). A labelled
        # full-tier PR must run the same complete package set as a nightly or
        # release run; workflow dispatch has no PR to scope against either.
        "cargo_test_scope": "pr" if tier == "pr" and event == "pull_request" else "full",
        "cargo_test_perry": {
            "total": PERRY_INTEGRATION_SHARDS,
            "shards": list(range(1, PERRY_INTEGRATION_SHARDS + 1)),
        },
        # gc-stress: one PR-subset runner or a sharded all-arms run. The
        # gc-stress fan-in validates exact coverage and applies liveness once
        # across the reconstructed whole-corpus report.
        "gc_stress": {
            "mode": "pr" if tier == "pr" else "all",
            "total": gc_stress_total,
            "shards": list(range(1, gc_stress_total + 1)),
        },
    }


# ---------------------------------------------------------------------------
# Presentation.
# ---------------------------------------------------------------------------
def table() -> str:
    lines = ["| job | pr | sweep | full |", "|---|:-:|:-:|:-:|"]
    for job, tiers in JOBS.items():
        cells = []
        for t in TIERS:
            mark = "yes" if t in tiers else ""
            if t == "pr" and job == "security_audit" and mark:
                mark = "deps only"
            if t == "pr" and job == "apple_ui_check" and mark:
                mark = "UIKit paths only"
            if t == "pr" and job == "lint":
                mark = "always"
            if job == "gap_suite" and mark:
                mark = f"{GAP_SHARDS}x, compiler paths only" if t == "pr" else f"{GAP_SHARDS}x"
            if job == "gc_stress" and mark:
                mark = f"{GC_STRESS_SHARDS[t]}x {'pr' if t == 'pr' else 'all'}"
            cells.append(mark)
        lines.append(f"| `{job.replace('_', '-')}` | " + " | ".join(cells) + " |")
    return "\n".join(lines)


# ---------------------------------------------------------------------------
# Self-test: the policy must be able to fail, and the invariants CLAUDE.md
# cares about must hold.
# ---------------------------------------------------------------------------
def _self_test() -> int:
    failures: list[str] = []

    def check(name: str, cond: bool):
        if not cond:
            failures.append(name)

    # 1. Tiers.
    check("PR is pr", derive_tier("pull_request", "refs/pull/1/merge", [], None) == "pr")
    check("labelled PR is full", derive_tier("pull_request", "refs/pull/1/merge", [EXTENDED_LABEL], None) == "full")
    check("push main is sweep", derive_tier("push", "refs/heads/main", [], None) == "sweep")
    check("tag is full", derive_tier("push", "refs/tags/v0.5.9999", [], None) == "full")
    check("schedule is full", derive_tier("schedule", "refs/heads/main", [], None) == "full")
    check("nightly cron is full", derive_tier("schedule", "refs/heads/main", [], None, NIGHTLY_CRON) == "full")
    check("any other cron is the sweep backstop", derive_tier("schedule", "refs/heads/main", [], None, "47 */2 * * *") == "sweep")
    backstop = plan("schedule", "refs/heads/main", schedule="47 */2 * * *")
    check("sweep backstop runs windows but not parity", backstop["jobs"]["windows_build"] and not backstop["jobs"]["parity"])
    check("dispatch default is full", derive_tier("workflow_dispatch", "refs/heads/x", [], None) == "full")
    check("dispatch tier honoured", derive_tier("workflow_dispatch", "refs/heads/x", [], "sweep") == "sweep")

    # 2. PR scope.
    docs = plan("pull_request", "refs/pull/1/merge", changed=["docs/src/foo.md", "README.md"])
    check("docs-only PR: lint on", docs["jobs"]["lint"])
    check("docs-only PR: gap suite off", not docs["jobs"]["gap_suite"])
    check("docs-only PR: cargo-test off", not docs["jobs"]["cargo_test"])
    check("docs-only PR: security-audit off", not docs["jobs"]["security_audit"])
    check("docs-only PR flagged", docs["scope"]["docs_only"])

    core = plan("pull_request", "refs/pull/1/merge", changed=["crates/perry-runtime/src/gc/mod.rs"])
    check("core PR: gap suite on", core["jobs"]["gap_suite"])
    check("core PR: gc-stress on", core["jobs"]["gc_stress"])
    check("core PR: WASI execution on without extended label", core["jobs"]["wasi_execution"])
    check("docs-only PR: WASI execution off", not docs["jobs"]["wasi_execution"])
    check("core PR: web-runtime-browser on", core["jobs"]["web_runtime_browser"])
    check("docs-only PR: web-runtime-browser off", not docs["jobs"]["web_runtime_browser"])
    check("core PR: web-doc-examples on", core["jobs"]["web_doc_examples"])
    check("docs-only PR: web-doc-examples off", not docs["jobs"]["web_doc_examples"])
    check("core PR: gc-stress is one PR-subset shard", core["gc_stress"] == {"mode": "pr", "total": 1, "shards": [1]})
    check("core PR: e2e-scoped on", core["jobs"]["e2e_scoped"])
    check("core PR: parity-scoped on", core["jobs"]["parity_scoped"])
    check("docs-only PR: parity-scoped off", not docs["jobs"]["parity_scoped"])
    check("core PR: gc call-effects sidecar check on", core["jobs"]["gc_call_effects"])
    check("docs-only PR: gc call-effects sidecar check off", not docs["jobs"]["gc_call_effects"])
    check("core PR: windows off", not core["jobs"]["windows_build"])
    check("core PR: parity off", not core["jobs"]["parity"])
    check("core PR: security-audit off (no deps change)", not core["jobs"]["security_audit"])
    check("compiler PR: 12 gap shards over the language folders", core["gap"] == {
        "total": 12, "shards": list(range(1, 13)), "selectors": "language typescript", "run": True})
    owned = plan("pull_request", "refs/pull/1/merge", changed=["crates/perry-runtime/src/fs/mod.rs"])
    check("PR of an owned module: no gap shard", not owned["gap"]["run"])
    check("PR of an owned module: the builds gc-stress links stay on", owned["jobs"]["gap_suite"])
    check("docs-only PR: no gap shard", not docs["gap"]["run"])
    check("core PR: cargo-test scoped", core["cargo_test_scope"] == "pr")

    check("runtime PR: apple-ui-check on (UIKit dependency)", core["jobs"]["apple_ui_check"])
    check("codegen PR: apple-ui-check off", not plan("pull_request", "refs/pull/1/merge", changed=["crates/perry-codegen/src/lib.rs"])["jobs"]["apple_ui_check"])
    check("docs-only PR: apple-ui-check off", not docs["jobs"]["apple_ui_check"])
    closure = _workspace_closure(UIKIT_CRATES)
    check("UIKit closure follows path deps", {"crates/perry-runtime", "crates/perry-ffi", "crates/perry-abi"} <= set(closure))
    check("UIKit closure skips unrelated crates", "crates/perry-codegen" not in closure and "crates/perry-ui-macos" not in closure)
    check("closure follows paths outside crates/", any(c.startswith("third_party/") for c in _workspace_closure(("perry-wasm-host-native",))))
    uikit = plan("pull_request", "refs/pull/1/merge", changed=["crates/perry-ui-apple/src/uikit/button.rs"])
    check("UIKit PR: apple-ui-check on", uikit["jobs"]["apple_ui_check"])
    check("UIKit PR: rest of the PR tier on", uikit["jobs"]["gap_suite"])
    for path in ("Cargo.lock", "Cargo.toml", ".cargo/config.toml", "rust-toolchain.toml", ".github/workflows/test.yml"):
        check(f"{path} PR: apple-ui-check on", plan("pull_request", "refs/pull/1/merge", changed=[path])["jobs"]["apple_ui_check"])
    check("docs inside a UIKit crate: apple-ui-check off", not plan("pull_request", "refs/pull/1/merge", changed=["crates/perry-runtime/README.md"])["jobs"]["apple_ui_check"])
    check("macOS UI PR: apple-ui-check off", not plan("pull_request", "refs/pull/1/merge", changed=["crates/perry-ui-macos/src/app.rs"])["jobs"]["apple_ui_check"])

    deps = plan("pull_request", "refs/pull/1/merge", changed=["Cargo.lock"])
    check("deps PR: security-audit on", deps["jobs"]["security_audit"])
    check("deps PR: core (lockfile changes the build)", deps["jobs"]["cargo_test"])
    check("deps PR: WASI execution on", deps["jobs"]["wasi_execution"])

    empty = plan("pull_request", "refs/pull/1/merge", changed=[])
    check("empty listing is treated as core", empty["jobs"]["gap_suite"] and empty["scope"]["unknown"])
    check("unknown diff cannot skip the gap lane", empty["gap"]["selectors"].split() == list(GAP_FOLDERS))
    check("unknown diff cannot skip WASI execution", empty["jobs"]["wasi_execution"])
    check("unknown diff cannot skip apple-ui-check", empty["jobs"]["apple_ui_check"])

    # The gate's own wiring and the shared actions are core even though the
    # rest of .github/ is not.
    check("test.yml change is core", is_core(".github/workflows/test.yml"))
    check("Actions routing catalog is core", is_core("scripts/ci/actions_catalog.json"))
    check("Actions router is core", is_core("scripts/ci/actions_plan.py"))
    check("Actions topology audit is core", is_core("scripts/ci/check_actions_topology.py"))
    check("shared action change is core", is_core(".github/actions/setup-llvm23/action.yml"))
    check("other workflow change is not core", not is_core(".github/workflows/benchmark.yml"))
    check("nested .md is not core", not is_core("crates/perry/README.md"))
    check("AGENTS.md is core (lint doc-claim audits)", is_core("AGENTS.md"))
    check("a .ts test file is core", is_core("tests/parity/language/array/sort.ts"))
    check("scripts are core", is_core("scripts/parity.py"))
    check("generated api docs are core", is_core("docs/api/perry.d.ts"))
    check("a docs example is core", is_core("docs/examples/ui/counter.ts"))
    example = plan("pull_request", "refs/pull/1/merge", changed=["docs/examples/ui/counter.ts"])
    check("a docs example alone is not docs-only", not example["scope"]["docs_only"])
    check("a docs example alone: web-doc-examples on", example["jobs"]["web_doc_examples"])
    check("a docs example alone: WASI execution on", example["jobs"]["wasi_execution"])

    # 3. Sweep and full.
    sweep = plan("push", "refs/heads/main")
    check("sweep: windows on", sweep["jobs"]["windows_build"] and sweep["jobs"]["windows_arm64_build"])
    check("sweep: binary-size off (full-tier link-absence/size gate)", not sweep["jobs"]["binary_size"])
    check("sweep: parity off", not sweep["jobs"]["parity"])
    check("sweep: perry integration shards off", not sweep["jobs"]["cargo_test_perry"])
    check("sweep: e2e-scoped off", not sweep["jobs"]["e2e_scoped"])
    check("sweep: parity-scoped off", not sweep["jobs"]["parity_scoped"])
    check("sweep: gap lane runs every folder", sweep["gap"]["run"] and sweep["gap"]["selectors"].split() == list(GAP_FOLDERS))
    check("sweep: cargo-test full", sweep["cargo_test_scope"] == "full")
    check("sweep: security-audit on", sweep["jobs"]["security_audit"])
    check("sweep: apple-ui-check on", sweep["jobs"]["apple_ui_check"])
    check("sweep: full GC matrix has four shards", sweep["gc_stress"] == {"mode": "all", "total": 4, "shards": [1, 2, 3, 4]})

    full = plan("schedule", "refs/heads/main")
    check("full: every job except the PR-scoped ones",
          all(v for k, v in full["jobs"].items() if k not in ("e2e_scoped", "parity_scoped")))
    check("full: no PR-scoped job", not full["jobs"]["e2e_scoped"] and not full["jobs"]["parity_scoped"])
    check(
        "full: perry integrations sharded",
        full["cargo_test_perry"]
        == {
            "total": PERRY_INTEGRATION_SHARDS,
            "shards": list(range(1, PERRY_INTEGRATION_SHARDS + 1)),
        },
    )
    check("full: gap lane runs like the sweep", full["gap"] == sweep["gap"])
    check("parity links gap-suite-build's artifact", set(JOBS["parity"]) <= set(JOBS["gap_suite"]))
    check("gc-call-effects runs with the gap-suite builds it downloads", JOBS["gc_call_effects"] == JOBS["gap_suite"])
    check("gc-stress links the gap-suite builds", JOBS["gc_stress"] == JOBS["gap_suite"])
    check("web-runtime-browser runs wherever wasi-execution-p1 builds its kit", JOBS["web_runtime_browser"] == JOBS["wasi_execution"])
    check("web-doc-examples runs wherever wasi-execution-p1 builds its kit", JOBS["web_doc_examples"] == JOBS["wasi_execution"])
    check("test262 links gap-suite-build's artifact", set(JOBS["test262"]) <= set(JOBS["gap_suite"]))
    check("full: parity sharded", full["parity"]["shards"] == list(range(1, PARITY_SHARDS + 1)))
    check("full: full GC matrix has four shards", full["gc_stress"] == {"mode": "all", "total": 4, "shards": [1, 2, 3, 4]})

    labelled = plan("pull_request", "refs/pull/1/merge", labels=[EXTENDED_LABEL], changed=["README.md"])
    check("labelled PR runs the full tier regardless of scope", labelled["jobs"]["parity"] and labelled["jobs"]["gap_suite"])
    check("labelled full-tier PR runs the full cargo-test scope", labelled["cargo_test_scope"] == "full")

    snap = plan("workflow_dispatch", "refs/heads/x", tier_input="pr")
    check("dispatch --tier pr runs every gap folder", snap["gap"]["selectors"].split() == list(GAP_FOLDERS))
    check("dispatch --tier pr has no PR to scope e2e against", not snap["jobs"]["e2e_scoped"])
    check("dispatch --tier pr has no PR to scope parity against", not snap["jobs"]["parity_scoped"])
    check("dispatch --tier pr runs cargo-test unscoped (no PR to read)", snap["cargo_test_scope"] == "full")

    # 4. The gc_gate_wiring_check contract: `gc-stress` is a registered
    #    moving-GC gate and MUST be main-line reachable (push:main or
    #    schedule). The checker cannot see through fromJSON(plan), so this is
    #    where that guarantee lives.
    check("gc-stress reachable on push:main", sweep["jobs"]["gc_stress"] and sweep["gc_stress"]["mode"] == "all")
    check("gc-stress reachable on schedule", full["jobs"]["gc_stress"] and full["gc_stress"]["mode"] == "all")

    # 5. Sabotage: the checker can fail.
    check("sabotage: a job cannot be in no tier", all(JOBS.values()))
    check("sabotage: unknown event raises", _raises(lambda: derive_tier("issue_comment", "x", [], None)))

    if failures:
        print("ci_plan --self-test FAILED:", file=sys.stderr)
        for f in failures:
            print(f"  - {f}", file=sys.stderr)
        return 1
    print(f"ci_plan --self-test: {len(JOBS)} jobs, 3 tiers, all invariants hold")
    return 0


def _raises(fn) -> bool:
    try:
        fn()
    except SystemExit:
        return True
    return False


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--event")
    ap.add_argument("--ref", default="")
    ap.add_argument("--labels", default="", help="comma-separated PR label names")
    ap.add_argument("--changed-files", help="file with one changed path per line (PR only)")
    ap.add_argument("--tier", choices=TIERS, help="workflow_dispatch tier input")
    ap.add_argument("--schedule", help="the firing cron string (github.event.schedule)")
    ap.add_argument("--table", action="store_true", help="print the tier table as markdown")
    ap.add_argument("--self-test", action="store_true")
    args = ap.parse_args(argv)

    if args.self_test:
        return _self_test()
    if args.table:
        print(table())
        return 0
    if not args.event:
        ap.error("--event is required")

    changed: list[str] = []
    if args.changed_files:
        with open(args.changed_files, encoding="utf-8") as fh:
            changed = [ln.rstrip("\n") for ln in fh if ln.strip()]
    labels = [s.strip() for s in args.labels.split(",") if s.strip()]

    p = plan(
        args.event,
        args.ref,
        labels=labels,
        changed=changed,
        tier_input=args.tier,
        schedule=args.schedule,
    )
    out = json.dumps(p, separators=(",", ":"), sort_keys=True)
    print(json.dumps(p, indent=2, sort_keys=True))
    gh_out = os.environ.get("GITHUB_OUTPUT")
    if gh_out:
        with open(gh_out, "a", encoding="utf-8") as fh:
            fh.write(f"plan={out}\n")
            fh.write(f"tier={p['tier']}\n")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
