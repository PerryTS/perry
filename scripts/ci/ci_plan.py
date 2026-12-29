#!/usr/bin/env python3
"""Decide which jobs a workflow run executes: the one place that does.

The `plan` job of test.yml, gc.yml, compiler-runtime.yml and maintenance.yml runs
this script. Every other job asks `contains(fromJSON(needs.plan.outputs.jobs), '<id>')`.

test.yml has three tiers. JOBS gives each job its tiers:
  pr     a pull request: the jobs that its changed files can break
  sweep  main, after a merge and every two hours: every `sweep` job, unscoped
  full   the night, a release tag, a dispatch, the label `run-extended-tests`

On a pull request a job runs when a changed file belongs to a crate that the job
builds (cargo metadata knows which), or matches the job's own paths. A file that no
rule knows runs every job that builds a crate, so a new folder is tested too much, not too
little; a job that has only paths of its own still waits for them. The other suites, SUITES, run on their cron, at a release tag or by hand.

  ci_plan.py --table                    the job x tier table of docs/src/testing/ci-tiers.md
  ci_plan.py --changes                  which jobs ten typical changes run
  git diff --name-only origin/main | ci_plan.py --event pull_request --changed-files -
"""

from __future__ import annotations

import argparse
import fnmatch
import json
import os
import posixpath
import re
import sys
from dataclasses import dataclass
from functools import cache
from pathlib import Path

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import ci_e2e_scope  # noqa: E402
import ci_test_scope  # noqa: E402
import test_owners  # noqa: E402
from workspace_architecture import excluded_members, load_policy  # noqa: E402

REPO = Path(__file__).resolve().parents[2]
EXTENDED = "run-extended-tests"
CC_PARITY = "run-cc-parity"

# The crons of test.yml. Those of the other suites are in SUITES.
NIGHTLY_CRON = "0 4 * * *"
SWEEP_CRON = "47 */2 * * *"

TIERS = ("pr", "sweep", "full")
ALL = TIERS
PR = ("pr",)
LATE = ("sweep", "full")
FULL = ("full",)


@dataclass(frozen=True)
class Job:
    tiers: tuple[str, ...]
    # Pull requests only. The packages the job builds: a change in one of them, or
    # in a crate they are built from, runs the job. `*` is every crate that builds on Linux.
    crates: tuple[str, ...] = ()
    paths: tuple[str, ...] = ()
    # Runs whole programs. A `perry-ext-*` crate does not start such a job: the parity
    # folders of test_owners.py run the programs that use it.
    programs: bool = False
    # Decided by a selector below instead, and what the table says about it.
    selector: str = ""


# What a compiled program is made of: the compiler and the archives it links.
PROGRAM = ("perry", "perry-runtime-static", "perry-stdlib-static")
UIKIT = ("perry-ui-ios", "perry-ui-tvos", "perry-ui-visionos", "perry-ui-watchos")
WASM = ("crates/*wasi*", "crates/*wasm*", "crates/*component*", "crates/perry-wit/*",
        "scripts/wasi/*", "tests/integration/wasi/*", "tests/integration/wasm/*",
        "tests/integration/harnesses/wasi*")
WEB = WASM + ("tests/web-runtime/*", "tests/web-doc-examples/*", "docs/examples/*",
              "scripts/check/web_runtime_size_budget.py")
SECURITY = ("Cargo.lock", "Cargo.toml", "*/Cargo.toml", "deny.toml", "rust-toolchain.toml",
            "package.json", "package-lock.json", ".npmrc", "external-tools.json",
            ".github/dependabot.yml", ".github/workflows/*", ".github/actions/*",
            "scripts/deps/*", "scripts/check/dependency-soak-is-current.mts",
            "scripts/check/external-tools-are-valid.mts", "npm/*", ".claude/*")

# Keyed by the job id in test.yml.
JOBS: dict[str, Job] = {
    "lint": Job(ALL, selector="always"),
    "docs": Job(("pr", "sweep"), paths=("README.md", "docs/*", "scripts/check/check_docs.py", "crates/perry-doc-tests/*")),
    "zizmor": Job(("pr", "sweep"), paths=(".github/*",)),
    # Nightly, not at every sweep: the sources do not move with each merge.
    "security-audit": Job(("pr", "full"), paths=SECURITY),
    "security-audit-soak": Job(("pr", "full"), paths=SECURITY),
    "security-audit-config": Job(("pr", "full"), paths=SECURITY),
    "check": Job(ALL, ("perry", "perry-stdlib"),
                 ("docs/api/*", "docs/src/api/*", "scripts/regen_api_docs.sh")),
    "clippy": Job(ALL, ("*",), ("scripts/check/check_auto_optimize_features.sh",)),
    "warnings": Job(ALL, ("*",)),
    "windows-check": Job(ALL, ("perry-runtime", "perry-stdlib")),
    "cargo-test": Job(ALL, selector="changed crates, the crates that use them, and those whose unit tests read a changed file"),
    "e2e-scoped": Job(PR, selector="changed suites of `crates/*/tests/`"),
    "parity-scoped": Job(PR, selector="folders of `test_owners.py`"),
    "gap-suite-build": Job(ALL, selector="when a job below links it"),
    "gap-suite-build-instr": Job(ALL, selector="when a job below links it"),
    "gap-suite": Job(ALL, selector="compiler folders of `test_owners.py`"),
    "gc-stress": Job(ALL, PROGRAM, ("scripts/gc/*",), programs=True),
    "gc-call-effects-linux": Job(ALL, ("perry-runtime-static", "perry-stdlib-static", "perry-gc-effects"),
                                 ("scripts/gc_call_effects/*",), programs=True),
    "gc-call-effects": Job(ALL, paths=("crates/perry-gc-effects/*", "scripts/gc_call_effects/*")),
    "wasi-execution-p1": Job(ALL, PROGRAM, WEB, programs=True),
    "web-runtime-browser": Job(ALL, PROGRAM, WEB, programs=True),
    "web-doc-examples": Job(ALL, PROGRAM, WEB, programs=True),
    "wasi-native": Job(ALL, paths=WASM),
    "wasi-component-units": Job(ALL, paths=WASM),
    "wasi-execution": Job(ALL, paths=WASM),
    "wasi-components": Job(ALL, paths=WASM),
    "wasi-p1-host": Job(ALL, paths=WASM),
    "apple-ui-check": Job(ALL, UIKIT, ("crates/perry-ui-macos/*",)),
    "ui-check": Job(ALL, paths=("crates/perry-ui/*", "crates/perry-ui-android/*", "crates/perry-ui-gtk4/*")),
    "windows-build": Job(ALL, paths=("crates/perry-ui-windows*",)),
    "windows-arm64-build": Job(LATE),
    "compiler-output-regression": Job(LATE),
    "repsel-census": Job(LATE),
    "harmonyos-smoke": Job(LATE),
    "cargo-test-perry": Job(FULL),
    "parity": Job(FULL),
    "test262": Job(FULL),
    "compile-smoke": Job(FULL),
    "native-abi-evidence-packet": Job(FULL),
    "drizzle-mysql-smoke": Job(FULL),
    "ink-link-smoke": Job(FULL),
    "effect-basic-smoke": Job(FULL),
    "doc-tests": Job(FULL),
    "binary-size": Job(FULL),
}

# The jobs that download the two builds of gap-suite-build and gap-suite-build-instr.
BUILD_USERS = ("gap-suite", "parity-scoped", "gc-stress", "gc-call-effects-linux", "parity", "test262")

# Files that no compiled job reads. `lint` runs on every pull request and tests the
# scripts and the tooling; the rest is read by a nightly suite or by people.
QUIET = (
    "*.md", "docs/*", "changelog/*", "changelog.d/*", "benchmarks/*", "examples/*", "npm/*",
    "packages/*", "packaging/*", "LICENSE*", ".git*", ".claude/*", ".mbx.toml", "llms.txt", "tak.toml",
    "deny.toml", ".npmrc", "rustfmt.toml", "Dockerfile*", "docker-compose.yml", "Makefile",
    "scripts/bench/*", "scripts/check/*", "scripts/ci/*", "scripts/debug/*", "scripts/deps/*",
    "scripts/generate/*", "scripts/release/*", "scripts/run_lint_gates.sh",
    "scripts/test_affected_crates.sh", "scripts/dev_build.sh",
    "tests/tooling/*", "tests/compat/*", "tests/parity/*", "tests/coverage/*",
    "tests/integration/android/*", "tests/integration/audio/*", "tests/integration/e2e/*",
    "tests/integration/release/*", "tests/integration/ui/*",
)
# Exceptions to QUIET: the PR tier itself, and the script that runs its unit tests.
LOUD = (".github/workflows/test.yml", ".github/actions/*", "scripts/ci/runtime_test_batches.py")


@dataclass(frozen=True)
class Suite:
    workflow: str
    cron: str = ""
    tag: bool = False  # runs at a release tag
    label: str = ""  # runs on a pull request that has this label and changes code
    event: str = ""
    main_only: bool = False  # writes to the repository, so a dispatch must stand on main


SUITES: dict[str, Suite] = {
    "coverage": Suite("test.yml", "0 4 * * 1"),
    "npm-launcher": Suite("test.yml"),
    "wasi-hosts": Suite("test.yml"),
    "windows-parity-snapshots": Suite("test.yml"),
    "gc-ratchet": Suite("gc.yml", "7 */6 * * *", True, EXTENDED),
    "gc-moving-witnesses": Suite("gc.yml", "12 */6 * * *", True, EXTENDED),
    "gc-root-dominance": Suite("gc.yml", "17 */6 * * *", True, EXTENDED),
    "gc-native-roots": Suite("gc.yml", "37 */6 * * *", True, EXTENDED),
    "gc-ptr-shape-off-witness": Suite("gc.yml", "47 */6 * * *", True, EXTENDED),
    "gc-parse-churn-gate": Suite("gc.yml", "57 */6 * * *", True, EXTENDED),
    "llvm-inprocess": Suite("compiler-runtime.yml", "42 */6 * * *", True, EXTENDED),
    "cc-parity": Suite("compiler-runtime.yml", label=CC_PARITY),
    "eh-transport": Suite("compiler-runtime.yml", "32 */6 * * *", True, EXTENDED),
    "ext-link": Suite("compiler-runtime.yml", "52 4 * * *", True, EXTENDED),
    "node-compat-matrix": Suite("compiler-runtime.yml", "57 4 * * *"),
    "node-core-subset": Suite("compiler-runtime.yml", "17 3 * * *"),
    "feature-matrix": Suite("compiler-runtime.yml", "43 4 * * *"),
    "wasi-check": Suite("compiler-runtime.yml", "41 2 * * *", label=EXTENDED),
    "npm-package-sweep": Suite("compiler-runtime.yml", "25 5 * * *"),
    "container-tests": Suite("compiler-runtime.yml", "30 3 * * *", True, EXTENDED),
    "simctl-tests": Suite("compiler-runtime.yml", tag=True),
    "next-app-route": Suite("compiler-runtime.yml", "17 3 * * *"),
    "auto-opt-app-patterns": Suite("compiler-runtime.yml", "22 */6 * * *", True, EXTENDED),
    "benchmark": Suite("compiler-runtime.yml", "0 3 * * *", True, event="release"),
    "tak-performance": Suite("compiler-runtime.yml", "30 4 * * *", True),
    "tls-budget": Suite("compiler-runtime.yml", "27 */6 * * *", True, EXTENDED),
    "docs-links": Suite("maintenance.yml", "23 5 * * 1"),
    "docs": Suite("maintenance.yml"),
    "ci-queue-reaper": Suite("maintenance.yml", "13,43 * * * *", main_only=True),
    "auto-label": Suite("maintenance.yml", "13,43 * * * *", main_only=True),
    "gate-freshness": Suite("maintenance.yml", "5 */2 * * *", main_only=True),
    "gate-failure-watch": Suite("maintenance.yml", event="workflow_run"),
    "soak-autofix": Suite("maintenance.yml", "17 0 * * *", main_only=True),
    "npm-publish-freshness": Suite("maintenance.yml", "20 7 * * *", main_only=True),
    "delete-retired-runs": Suite("maintenance.yml", main_only=True),
}

# Folders of the gap suite outside a pull request; test_owners.py picks them on one.
GAP_FOLDERS = ("language", "typescript", "perry", "npm")
# A sixth of all GAP_FOLDERS exhausts the job's 110 minutes; two folders fit in six shards.
GAP_SHARDS = {"pr": 6, "sweep": 12, "full": 12}
# About 500 cases a shard, under the job's 300 minutes.
PARITY_SHARDS = 16
# The whole corpus is about 1.1 CPU seconds a case: an hour for each 4-core shard.
TEST262_SHARDS = 16
# Keeps the integration suites of `perry` under 90 minutes with a cold cache.
PERRY_INTEGRATION_SHARDS = 8
# One bounded subset on a pull request; a single runner cannot finish every arm.
GC_STRESS_SHARDS = {"pr": 1, "sweep": 4, "full": 4}


def matches(path: str, patterns: tuple[str, ...]) -> bool:
    """`*` crosses `/`, so `docs/*` is the whole folder."""
    return any(fnmatch.fnmatchcase(path, pattern) for pattern in patterns)


@cache
def metadata() -> dict:
    return ci_test_scope._load_metadata()


@cache
def built_from(roots: tuple[str, ...]) -> frozenset[str]:
    """The workspace crates that a build of `roots` compiles; dev dependencies are not."""
    needs = {p["name"]: {d["name"] for d in p["dependencies"] if d["kind"] != "dev"}
             for p in metadata()["packages"]}
    if roots == ("*",):
        return frozenset(needs) - excluded_members(load_policy(), "host-compatible")
    seen: set[str] = set()
    todo = list(roots)
    while todo:
        name = todo.pop()
        if name in needs and name not in seen:
            seen.add(name)
            todo += needs[name]
    return frozenset(seen)


@cache
def crate_dirs() -> dict[str, str]:
    return ci_test_scope._dir_to_pkg(metadata())


def crate_of(path: str) -> str | None:
    parts = path.split("/")
    return crate_dirs().get(parts[1]) if len(parts) > 2 and parts[0] == "crates" else None


def is_test_only(path: str) -> bool:
    """Rust that `cargo build` and `cargo test --lib --bins` do not compile.

    A fixture beside it may be: unit tests in `src/` read some with `include_str!`.
    """
    parts = path.split("/")
    return (len(parts) > 3 and parts[0] == "crates" and parts[2] in ("tests", "benches", "examples")
            and path.endswith(".rs"))


@cache
def embedded() -> dict[str, set[str]]:
    """Paths outside `src/` that the sources of a crate name, and the crates that name them.

    Unit tests compile cases and fixtures in with `include_str!`, or read them from the
    manifest directory. In `concat!("../dir/", $name, ".ts")` the name is another literal.
    """
    found: dict[str, set[str]] = {}
    for folder, package in crate_dirs().items():
        crate = f"crates/{folder}"
        for source in (REPO / crate / "src").rglob("*.rs"):
            text = source.read_text(encoding="utf-8")
            here = source.parent.relative_to(REPO).as_posix()
            for name in re.findall(r'"/?((?:\.\./)+[^"\s{}]+|tests/[^"\s{}]+)"', text):
                rests = re.findall(r'"([\w-][\w./-]*)"', text) if name.endswith("/") else [""]
                for base in (here, crate, "."):
                    for rest in rests:
                        path = posixpath.normpath(posixpath.join(base, name + rest))
                        if "/" in path and path != crate and not path.startswith(("../", crate + "/src")):
                            found.setdefault(path, set()).add(package)
    return found


def embedders(path: str) -> set[str]:
    """The crates whose unit tests may read this file."""
    parts = path.split("/")
    names = ["/".join(parts[:n]) for n in range(2, len(parts) + 1)] + [os.path.splitext(path)[0]]
    return set().union(*(embedded().get(name, ()) for name in names))


def is_unknown(path: str) -> bool:
    """No rule says what this path can break, so it can break everything."""
    if matches(path, LOUD):
        return True
    if crate_of(path) or matches(path, QUIET):
        return False
    return not any(matches(path, job.paths) for name, job in JOBS.items() if not name.startswith("security"))


def test_packages(changed: list[str], full: bool) -> list[dict[str, str]]:
    """The legs of cargo-test: a shard and its packages."""
    if full:
        return [{"shard": "full", "packages": " ".join(sorted(ci_test_scope._testable_members(metadata())))}]
    packages = set(ci_test_scope.select([p for p in changed if not is_test_only(p)], metadata()))
    packages |= set().union(*map(embedders, changed)) & set(ci_test_scope._testable_members(metadata()))
    legs: dict[str, list[str]] = {}
    for name in ci_test_scope.with_tests(packages, metadata()):
        legs.setdefault(ci_test_scope.unit_shard(name), []).append(name)
    if "perry-ffi" in packages:
        legs.setdefault("runtime", [])  # its ABI mirror test is a step of that leg
    return [{"shard": shard, "packages": " ".join(names)} for shard, names in sorted(legs.items())]


def derive_tier(event: str, ref: str, labels: list[str], tier_input: str | None, schedule: str | None) -> str:
    if event == "pull_request":
        return "full" if EXTENDED in labels else "pr"
    if event == "push":
        return "full" if ref.startswith("refs/tags/") else "sweep"
    if event == "schedule":
        return "sweep" if schedule == SWEEP_CRON else "full"
    if event == "workflow_dispatch":
        return tier_input or "full"
    raise SystemExit(f"ci_plan: unsupported event {event!r}")


def pr_jobs(changed: list[str]) -> set[str]:
    if not changed:  # nobody knows what changed
        return {name for name, job in JOBS.items() if "pr" in job.tiers}
    unknown = any(is_unknown(p) for p in changed)
    code = [p for p in changed if not p.endswith(".md")]
    linux = {crate_of(p) for p in code} - {None}
    crates = {crate_of(p) for p in code if not is_test_only(p)} - {None}
    programs = {name for name in crates if not name.startswith("perry-ext-")}
    on = {"lint"}
    for name, job in JOBS.items():
        if "pr" not in job.tiers or job.selector:
            continue
        touched = linux if job.crates == ("*",) else programs if job.programs else crates
        if (unknown and job.crates or touched & built_from(job.crates)
                or any(matches(p, job.paths) for p in changed)):
            on.add(name)
    if ci_e2e_scope.select(changed, str(REPO)) or ci_e2e_scope.SUITE_EXCLUSIONS:
        on.add("e2e-scoped")
    if test_owners.selectors(REPO, changed):
        on.add("parity-scoped")
    if unknown or test_owners.compiler_selectors(changed):
        on.add("gap-suite")
    return on


def core_plan(event: str, ref: str, labels: list[str], changed: list[str], tier: str) -> dict:
    scoped = event == "pull_request" and tier == "pr"
    if scoped:
        jobs = pr_jobs(changed)
        gap = test_owners.compiler_selectors(changed) or list(test_owners.COMPILER_ROOTS)
    else:
        # The jobs of PR alone read the diff of a pull request.
        jobs = {name for name, job in JOBS.items() if tier in job.tiers and job.tiers != PR}
        gap = list(GAP_FOLDERS)
    legs = test_packages(changed, full=not scoped or not changed)
    jobs.discard("cargo-test")
    if legs:
        jobs.add("cargo-test")
    if jobs & set(BUILD_USERS):
        jobs |= {"gap-suite-build", "gap-suite-build-instr"}

    def shards(total: int, first: int = 1) -> dict:
        return {"total": total, "shards": list(range(first, first + total))}

    return {
        "tier": tier,
        "jobs": [name for name in JOBS if name in jobs],
        "cargo_test": {"scope": "full" if not scoped else "pr", "legs": legs},
        "cargo_test_perry": shards(PERRY_INTEGRATION_SHARDS),
        "gap": {**shards(GAP_SHARDS[tier]), "selectors": " ".join(gap)},
        "gc_stress": {**shards(GC_STRESS_SHARDS[tier]), "mode": "pr" if tier == "pr" else "all"},
        "parity": shards(PARITY_SHARDS),
        "test262": shards(TEST262_SHARDS, first=0),
    }


def suite_jobs(workflow: str, event: str, ref: str, labels: list[str], changed: list[str],
               suite: str | None, schedule: str | None) -> list[str]:
    own = {name: s for name, s in SUITES.items() if s.workflow == workflow}
    if event == "workflow_dispatch":
        if suite != "all" and suite not in own:
            raise SystemExit(f"ci_plan: {workflow} has no suite {suite!r}")
        picked = list(own) if suite == "all" else [suite]
        if ref != "refs/heads/main" and any(own[name].main_only for name in picked):
            raise SystemExit(f"ci_plan: {suite} may be dispatched only from main (got {ref})")
        return picked
    if event == "schedule":
        picked = [name for name, s in own.items() if s.cron == schedule]
        if not picked:
            raise SystemExit(f"ci_plan: {workflow} has no suite with the cron {schedule!r}")
        return picked
    if event == "push":
        return [name for name, s in own.items() if s.tag and ref.startswith("refs/tags/")]
    if event == "pull_request":
        code = not changed or any(crate_of(p) or is_unknown(p) for p in changed)
        return [name for name, s in own.items() if s.label and s.label in labels and code]
    return [name for name, s in own.items() if s.event == event]


def plan(workflow: str = "test.yml", *, event: str, ref: str = "refs/heads/main", labels: list[str] | None = None,
         changed: list[str] | None = None, suite: str | None = None, tier: str | None = None,
         schedule: str | None = None) -> dict:
    labels, changed = labels or [], changed or []
    if workflow != "test.yml":
        return {"tier": "", "jobs": suite_jobs(workflow, event, ref, labels, changed, suite, schedule)}
    if event == "workflow_dispatch" and suite not in (None, "core", "all"):
        core = [name for name in JOBS if name == suite or name.startswith(f"{suite}-")]
        return {"tier": "", "jobs": core or suite_jobs(workflow, event, ref, labels, changed, suite, schedule)}
    if event == "schedule" and schedule not in (NIGHTLY_CRON, SWEEP_CRON):
        return {"tier": "", "jobs": suite_jobs(workflow, event, ref, labels, changed, suite, schedule)}
    result = core_plan(event, ref, labels, changed, derive_tier(event, ref, labels, tier, schedule))
    if suite == "all":
        result["jobs"] += [name for name, s in SUITES.items() if s.workflow == workflow]
    return result


def table() -> str:
    """One row for each rule: jobs that follow the same one share it."""
    rows: dict[str, list[str]] = {}
    shown = {"gap-suite": GAP_SHARDS, "gc-stress": GC_STRESS_SHARDS,
             **{name: dict.fromkeys(TIERS, n) for name, n in (
                 ("parity", PARITY_SHARDS), ("test262", TEST262_SHARDS), ("cargo-test-perry", PERRY_INTEGRATION_SHARDS))}}
    for name, job in JOBS.items():
        when = "no"
        if "pr" in job.tiers:
            when = job.selector or "; ".join(filter(None, (
                "" if not job.crates else "any crate that builds on Linux" if job.crates == ("*",)
                else "what " + ", ".join(f"`{c}`" for c in job.crates) + " is built from",
                "" if not job.paths else ", ".join(f"`{p}`" for p in job.paths))))
        cells = [("yes" if name not in shown else f"{shown[name][t]}x") if t in job.tiers else "" for t in LATE]
        rows.setdefault(f"{when} | " + " | ".join(cells), []).append(f"`{name}`")
    return "\n".join(["| Jobs | On a pull request | sweep | full |", "|---|---|:-:|:-:|"]
                     + [f"| {', '.join(names)} | {rule} |" for rule, names in rows.items()])


# Ten typical pull requests. test_ci_plan.py pins the jobs of each one.
CHANGES = {
    "README": "README.md",
    "docs page": "docs/src/testing/ci-tiers.md",
    "parity case": "tests/parity/node-suite/path/apply-call/basic.ts",
    "perry-runtime": "crates/perry-runtime/src/gc/mod.rs",
    "perry-codegen": "crates/perry-codegen/src/lib.rs",
    "perry-ui-android": "crates/perry-ui-android/src/lib.rs",
    "perry-ext-zlib": "crates/perry-ext-zlib/src/lib.rs",
    "Cargo.lock": "Cargo.lock",
    "gc.yml": ".github/workflows/gc.yml",
    "benchmark": "benchmarks/arrays/read.ts",
}


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--workflow", default="test.yml")
    ap.add_argument("--event")
    ap.add_argument("--ref", default="refs/heads/main")
    ap.add_argument("--labels", default="", help="comma-separated label names of the pull request")
    ap.add_argument("--changed-files", help="a file with one changed path per line, or - for stdin")
    ap.add_argument("--suite", help="the `suite` input of a dispatch")
    ap.add_argument("--tier", help="the `tier` input of a dispatch")
    ap.add_argument("--schedule", help="the cron that fired")
    ap.add_argument("--table", action="store_true")
    ap.add_argument("--changes", action="store_true")
    args = ap.parse_args(argv)
    if args.table:
        print(table())
        return 0
    if args.changes:
        for name, path in CHANGES.items():
            print(f"{name}: {', '.join(plan(event='pull_request', changed=[path])['jobs'])}")
        return 0
    if not args.event:
        ap.error("--event is required")
    if args.event == "pull_request" and not args.changed_files:
        ap.error("--changed-files is required for a pull request")
    changed: list[str] = []
    if args.changed_files:
        text = sys.stdin.read() if args.changed_files == "-" else Path(args.changed_files).read_text(encoding="utf-8")
        changed = [line for line in text.splitlines() if line.strip()]
    result = plan(args.workflow, event=args.event, ref=args.ref, changed=changed, suite=args.suite or None,
                  labels=[label.strip() for label in args.labels.split(",") if label.strip()],
                  tier=args.tier or None, schedule=args.schedule)
    print(json.dumps(result, indent=2))
    if output := os.environ.get("GITHUB_OUTPUT"):
        with open(output, "a", encoding="utf-8") as fh:
            for key, value in (("plan", result), ("jobs", result["jobs"])):
                fh.write(f"{key}={json.dumps(value, separators=(',', ':'))}\n")
            fh.write(f"tier={result['tier']}\n")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
