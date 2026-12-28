#!/usr/bin/env python3
"""Assert the moving-GC gates are wired so that they CAN fail on `main`.

WHY THIS EXISTS
---------------
CLAUDE.md enumerates four ways a gate can be unable to fail. Every one of them
has bitten this repo, and each time the Actions page looked fine. This script
mechanises the check for the jobs that carry the moving-collector gates, so a
wiring regression is caught by `lint` (a REQUIRED context) instead of by
someone re-deriving it during an incident.

The specific miss it was written for (#7194): `gc-stress` carries
`scripts/gc/gc_repsel_matrix.sh`, the only CI execution of the `requires=move`
allocation-point arms over the representation corpus. It lives in `test.yml`,
whose `push:` trigger is **tags only** ("Direct pushes to main do NOT trigger
tests"), and its own `if:` listed `push`, `pull_request` and
`workflow_dispatch` — but NOT `schedule`. So on the nightly `main` run, which
that same file calls "the only backstop for integration-suite regressions a
scoped PR run can't see", the job was **skipped**: twelve consecutive nightly
runs, `skipped` every time. Between tags, nothing ran the matrix on `main`.
`language/array/representation/p4a3-ptr-numarray` was consequently red on ten arms for over a
week with no CI event to say so.

WHAT "MAIN-LINE" MEANS HERE, AND WHY TAGS DO NOT COUNT
------------------------------------------------------
A gate is main-line-reachable when it runs on a `push` to `main` or on a
`schedule`. A tag push does not count. Tags fire at release time, which is
after every merge the gate was supposed to adjudicate; a gate that only speaks
at tags cannot tell you which merge broke it, and it stayed silent for the
whole week this issue was open. The point of the check is drift detection
between releases.

This script does NOT check branch protection — a required-context list is
server-side state, not a file in the tree. That gap is real (hazard 2) and is
reported by `--list` for a human to act on; it cannot be enforced from here.

Usage:
    python3 scripts/ci/gc_gate_wiring_check.py            # check the repo
    python3 scripts/ci/gc_gate_wiring_check.py --self-test # check the checker
    python3 scripts/ci/gc_gate_wiring_check.py --list      # describe the gates
"""

from __future__ import annotations

import argparse
import re
import sys
from pathlib import Path
import json

REPO_ROOT = Path(__file__).resolve().parents[2]

# (workflow file, job id, what the job gates)
GATES = [
    (
        ".github/workflows/test.yml",
        "gc-stress-shard",
        "scripts/gc/gc_repsel_matrix.sh — the GC x representation-selection matrix, "
        "and the only CI execution of the requires=move allocation-point arms "
        "over the representation corpus",
    ),
    (
        ".github/workflows/test.yml",
        "gc-stress",
        "scripts/gc/gc_repsel_matrix_merge.py — the strict matrix fan-in that "
        "rejects missing shards and enforces corpus-wide liveness before "
        "full-suite-gate can pass",
    ),
    (
        ".github/workflows/gc-moving-witnesses.yml",
        "gc-moving-witnesses",
        "the stale-root reproducers in gc/ folders, run under "
        "PERRY_GC_MOVING_LOOP_POLLS=1 (the only arm in which they can fail)",
    ),
    (
        ".github/workflows/gc-root-dominance.yml",
        "gc-root-dominance",
        "scripts/gc/gc_root_dominance_check.py — the static shadow-slot dominance "
        "pass over emitted LLVM IR",
    ),
    (
        ".github/workflows/gc-root-dominance.yml",
        "gc-root-dominance-statepoints",
        "scripts/gc/gc_root_dominance_check.py --statepoints — the same static "
        "pass over the NATIVE root lowering (gc.statepoint relocation "
        "bundles), which has been the default on every walkable-frame target "
        "since #7370. Registered here in the same change that added it: the "
        "job above spent months being the checked one while the lowering it "
        "reads stopped shipping, and an unregistered sibling is how that "
        "repeats",
    ),
    (
        ".github/workflows/gc-ratchet.yml",
        "gc-ratchet",
        "the pinned GC counter ratchet",
    ),
    (
        ".github/workflows/gc-native-roots.yml",
        "gc-native-roots-complete",
        "the native-frame root arms (mandatory RS4GC / "
        "PERRY_GC_SAFEPOINT_ONLY / PERRY_STACKMAP_WALKER) — the fan-in that "
        "makes one context speak for all three, so adding an arm later never "
        "needs a branch-protection edit",
    ),
    (
        ".github/workflows/gc-parse-churn-gate.yml",
        "gc-parse-churn-gate",
        "scripts/gc/gc_parse_churn_layout_gate.sh — the tape=0 + from-space-scan "
        "parse-then-churn end-to-end check for the layout-state family "
        "(#7630/#7633/#7635/#7643/#7644), the one shape #7643's workload-free "
        "unit tests structurally cannot cover: a NEW materialiser path that "
        "forgets to finalize at all",
    ),
    (
        ".github/workflows/test.yml",
        "lint",
        "scripts/check/check_gc_env_knobs.py (--self-test, then the gate itself) — "
        "the only CI execution of the GC env-knob kill-policy check, which "
        "caught #8131's inverted PERRY_LL_RS4GC_STACKMAP_TRACE polarity. It is "
        "a STEP inside `lint` rather than a job of its own, so the job-level "
        "reachability question this script asks is the only wiring hazard it "
        "can have — and #8166 was filed believing it ran nowhere at all",
    ),
]

MAIN_LINE_EVENTS = ("push", "schedule")


# ---------------------------------------------------------------------------
# A deliberately small YAML reader.
#
# No PyYAML: nothing else in scripts/ imports it, and the lint runner's
# python3 is the stock image's. Workflow files are 2-space-indented and
# machine-written; the three shapes below are all this check needs.
# ---------------------------------------------------------------------------
def _block(text: str, header: str, indent: int) -> str:
    """The lines under `header` at `indent`, up to the next key at that indent."""
    pat = re.compile(rf"^{' ' * indent}{re.escape(header)}\s*:(.*)$", re.M)
    m = pat.search(text)
    if not m:
        return ""
    out = [m.group(1)]
    for line in text[m.end():].splitlines():
        if line.strip() and not line.startswith(" " * (indent + 1)):
            break
        out.append(line)
    return "\n".join(out)


def workflow_triggers(text: str) -> dict[str, str]:
    """Top-level `on:` keys -> their (possibly empty) sub-block."""
    on = _block(text, "on", 0)
    triggers: dict[str, str] = {}
    for m in re.finditer(r"^  ([a-z_]+)\s*:(.*)$", on, re.M):
        triggers[m.group(1)] = _block(on, m.group(1), 2)
    return triggers


def job_body(text: str, job_id: str) -> str:
    jobs = _block(text, "jobs", 0)
    return _block(jobs, job_id, 2)


def scalar(block: str, key: str, indent: int) -> str:
    """A scalar value, folding `>-` / `|` block scalars onto one line."""
    raw = _block(block, key, indent)
    if not raw:
        return ""
    first, _, rest = raw.partition("\n")
    first = first.strip()
    if first in (">-", ">", "|", "|-", ""):
        return " ".join(ln.strip() for ln in rest.splitlines() if ln.strip())
    return first


def job_steps(body: str) -> list[tuple[str, str, bool]]:
    """[(if-expression, run-script, opted-out-of-gating)] for each step.

    Both step spellings are parsed. `- name: x` / `run: …` puts `run` on its
    own line at indent 8; `- run: …` puts it on the dash line. Missing the
    second form would silently skip a step, which in a checker about
    unfailable gates would be its own joke.
    """
    steps = []
    for chunk in re.split(r"^      - ", body, flags=re.M)[1:]:
        chunk = "        " + chunk  # normalise the dash line to a plain key
        coe = bool(re.search(r"^        continue-on-error\s*:\s*true\s*$", chunk, re.M))
        steps.append((scalar(chunk, "if", 8), _block(chunk, "run", 8), coe))
    return steps


def event_admitted(expr: str, event: str) -> bool:
    """Does an `if:` expression let `event` through?

    Only `github.event_name` comparisons are interpreted. An `if:` that gates
    on something else (`github.ref`, a label, an input) is treated as
    admitting the event: this check exists to catch an event that is
    provably excluded, and guessing at the rest would produce false reds on
    correctly-wired gates.

    `!=` is handled explicitly. `github.event_name != 'pull_request'` — the
    spelling `gc-stress`'s own full-arm step uses — admits `schedule`, and
    reading it as an enumeration that omits `schedule` would have condemned
    a gate that works.
    """
    if not expr or "github.event_name" not in expr:
        return True
    neq = set(re.findall(r"github\.event_name\s*!=\s*'([a-z_]+)'", expr))
    eq = set(re.findall(r"github\.event_name\s*==\s*'([a-z_]+)'", expr))
    if event in neq:
        return False
    if eq:
        return event in eq
    return True


# ---------------------------------------------------------------------------
# The four checks.
# ---------------------------------------------------------------------------
def check_gate(text: str, job_id: str, wf_name: str) -> list[str]:
    problems: list[str] = []
    body = job_body(text, job_id)
    if not body:
        return [f"{wf_name}: job `{job_id}` not found — the gate was renamed or deleted"]

    triggers = workflow_triggers(text)
    job_if = scalar(body, "if", 4)
    steps = job_steps(body)
    # A step that runs a command and has not opted out of gating. `uses:`
    # setup steps are not gates and a green one proves nothing.
    gating = [(sif, run) for sif, run, coe in steps if run.strip() and not coe]

    # --- 1. main-line reachability -----------------------------------------
    # Job existence is not reachability, and neither is the job-level `if:`.
    # The subject is the gating STEP, and a step-level `if:` can exclude the
    # main-line event while the job around it reports success -- CLAUDE.md
    # hazard 4, the one this script is named for. `gc-stress` is the live
    # example: both of its matrix invocations carry their own `if:`.
    reachable = []
    for ev in MAIN_LINE_EVENTS:
        if ev not in triggers:
            continue
        if ev == "push":
            sub = triggers["push"]
            # tags-only push is not main-line (see the module docstring)
            if "branches" not in sub and "tags" in sub:
                continue
            if "branches" in sub and "main" not in sub:
                continue
        if not event_admitted(job_if, ev):
            continue
        if gating and not any(event_admitted(sif, ev) for sif, _ in gating):
            continue
        reachable.append(ev)
    if not reachable:
        have = ", ".join(sorted(triggers)) or "(none)"
        problems.append(
            f"{wf_name}: `{job_id}` never runs its gating command on main-line code. "
            f"Workflow triggers: {have}; job if: {job_if or '(none)'}. A gate that "
            f"only runs pre-merge and at tags cannot say which merge broke it — add "
            f"`schedule` (or a `push: branches: [main]`), and make sure both the "
            f"job's `if:` and at least one gating step's `if:` admit it."
        )

    # --- 2. job-level continue-on-error ------------------------------------
    if re.search(r"^    continue-on-error\s*:\s*true\s*$", body, re.M):
        problems.append(
            f"{wf_name}: `{job_id}` has job-level `continue-on-error: true` — it "
            f"reports failure without blocking anything."
        )

    # --- 3. gating steps must not swallow their exit status -----------------
    # Steps carrying their own `continue-on-error: true` are opted out on
    # purpose (informational stress runs) and are skipped by `gating`.
    for _sif, run in gating:
        for line in run.splitlines():
            stripped = line.strip()
            if not stripped or stripped.startswith("#"):
                continue
            if "|| true" in stripped:
                problems.append(
                    f"{wf_name}: `{job_id}` step swallows a failure with `|| true`: "
                    f"{stripped[:90]}"
                )
            # `checker | tee log` reports tee's status, not the checker's
            if re.search(r"\|\s*(tee|grep|head|tail)\b", stripped) and "set -o pipefail" not in run:
                problems.append(
                    f"{wf_name}: `{job_id}` pipes a gating command without "
                    f"`set -o pipefail`, so the shell reports the last stage's "
                    f"status: {stripped[:90]}"
                )

    # --- 4. concurrency must not cancel main-line runs ----------------------
    # Workflow level and job level both cancel, so both are read.
    for where, conc, ind in (
        ("workflow", _block(text, "concurrency", 0), 2),
        (f"job `{job_id}`", _block(body, "concurrency", 4), 6),
    ):
        if not conc:
            continue
        cancel = scalar(conc, "cancel-in-progress", ind)
        # `true` and `${{ true }}` are the same instruction wearing two hats.
        if re.fullmatch(r"(true|\$\{\{\s*true\s*\}\})", cancel):
            problems.append(
                f"{wf_name}: {where} `concurrency.cancel-in-progress` is "
                f"unconditionally true — on a deep runner queue every new merge "
                f"cancels the previous main run before it reaches a runner "
                f"(#7205). Scope it to pull_request."
            )
    return problems


# ---------------------------------------------------------------------------
# Self-test: the checker must be able to fail, too.
# ---------------------------------------------------------------------------
def check_schedule_group(text: str, wf_name: str) -> list[str]:
    """A scheduled workflow's concurrency group must vary per RUN.

    Hazard 3 in CLAUDE.md, third relapse (#7966). `cancel-in-progress: false`
    does not protect a main-line run: GitHub allows at most one PENDING run per
    concurrency group and cancels the previously pending one when a new run
    enters, regardless of that setting. So a group expression that evaluates to
    a CONSTANT for scheduled runs lets exactly one run — whichever grabbed the
    group first — ever execute, and silently cancels every later one with
    `jobs: 0`.

    #7205 fixed this for the `push: branches: [main]` arm by keying the group on
    `github.sha`, guarded by `github.event_name == 'push'`. #7856 then moved the
    main-line arm of ten gates from `push` to `schedule`, and the guard stopped
    matching: the expression fell through to `github.ref`, constant
    `refs/heads/main`, and #7205 came straight back on the new arm. Measured
    2026-08-12: all ten gates showed the identical signature — oldest run
    `queued` holding the group, the next two `cancelled` with zero jobs, newest
    `pending` — and `gate-freshness` itself, the alarm for exactly this, was
    cancelled the same way.

    `github.run_id` is unique per run and is the only context value that is
    unconditionally distinct for scheduled runs, so that is what this requires.
    A workflow that genuinely wants scheduled runs to coalesce has to say so by
    failing this check and arguing the exemption in review.
    """
    if "schedule" not in workflow_triggers(text):
        return []
    conc = _block(text, "concurrency", 0)
    if not conc:
        return []
    group = scalar(conc, "group", 2)
    if not group:
        return []
    if "github.run_id" in group:
        return []
    return [
        f"{wf_name}: has a `schedule:` trigger but its concurrency group does "
        f"not contain `github.run_id`, so it is CONSTANT across scheduled runs. "
        f"GitHub keeps at most one pending run per group and cancels the rest "
        f"with zero jobs, so only one scheduled run can ever execute (#7205, "
        f"relapsed as #7966). group: {group}"
    ]


def check_pipefail_early_exit_pipelines(text: str, wf_name: str) -> list[str]:
    """Reject liveness checks whose successful match can fail via SIGPIPE.

    `grep -q` intentionally closes its input after the first match. Under
    `pipefail`, feeding a large captured log through `echo ... | grep -q`
    therefore lets the upstream writer's SIGPIPE turn a successful liveness
    match into a failed step. Use a here-string or let grep read a file.
    """
    problems: list[str] = []
    for chunk in re.split(r"^      - ", text, flags=re.M)[1:]:
        chunk = "        " + chunk
        run = _block(chunk, "run", 8)
        if not re.search(r"\bset\s+-[a-z]*e[a-z]*\s+pipefail\b", run):
            continue
        for line in run.splitlines():
            stripped = line.strip()
            if re.search(r"\becho\b[^|\n]*\|\s*grep\b[^\n]*\s-q(?:\s|$)", stripped):
                problems.append(
                    f"{wf_name}: `pipefail` liveness check can report a false "
                    f"failure when `grep -q` closes early and `echo` receives "
                    f"SIGPIPE: {stripped[:90]}. Use a here-string or a file."
                )
    return problems


CLEAN = """\
name: X
on:
  pull_request:
  schedule:
    - cron: '0 4 * * *'
concurrency:
  group: x-${{ github.ref }}
  cancel-in-progress: ${{ github.event_name == 'pull_request' }}
jobs:
  gate:
    if: >-
      github.event_name == 'pull_request' ||
      github.event_name == 'schedule'
    runs-on: ubuntu-latest
    steps:
      - name: run it
        run: ./scripts/thing.sh
      - name: informational
        continue-on-error: true
        run: ./scripts/flaky.sh || true
"""


def _self_test() -> int:
    failures = []
    cases = 0

    def expect(name: str, text: str, want_substr: str | None):
        nonlocal cases
        cases += 1
        got = check_gate(text, "gate", "fixture.yml")
        if want_substr is None:
            if got:
                failures.append(f"{name}: expected clean, got {got}")
        else:
            if not any(want_substr in p for p in got):
                failures.append(f"{name}: expected a problem matching {want_substr!r}, got {got}")

    expect("clean fixture", CLEAN, None)

    # hazard 1: job-level continue-on-error
    expect(
        "continue-on-error",
        CLEAN.replace("    runs-on: ubuntu-latest", "    continue-on-error: true\n    runs-on: ubuntu-latest", 1),
        "continue-on-error: true",
    )

    # hazard 3: unconditional cancel-in-progress
    expect(
        "cancel-in-progress",
        CLEAN.replace("cancel-in-progress: ${{ github.event_name == 'pull_request' }}", "cancel-in-progress: true"),
        "cancel-in-progress",
    )

    # hazard: the job's `if:` drops the only main-line event (the #7194 shape)
    expect(
        "if drops schedule",
        CLEAN.replace(
            "      github.event_name == 'pull_request' ||\n      github.event_name == 'schedule'",
            "      github.event_name == 'pull_request'",
        ),
        "never runs its gating command on main-line code",
    )

    # hazard: workflow only pushes on tags, and has no schedule
    expect(
        "tags-only push",
        CLEAN.replace("  schedule:\n    - cron: '0 4 * * *'", "  push:\n    tags: ['v*']").replace(
            "      github.event_name == 'pull_request' ||\n      github.event_name == 'schedule'",
            "      github.event_name == 'pull_request' ||\n      github.event_name == 'push'",
        ),
        "never runs its gating command on main-line code",
    )

    # hazard: a gating step swallowing its exit status
    expect(
        "|| true in a gating step",
        CLEAN.replace("        run: ./scripts/thing.sh", "        run: ./scripts/thing.sh || true"),
        "|| true",
    )

    # the same, written in the inline `- run:` spelling. A parser that only
    # understood `- name:` steps would report this fixture clean.
    expect(
        "|| true in an inline step",
        CLEAN.replace("      - name: run it\n        run: ./scripts/thing.sh", "      - run: ./scripts/thing.sh || true"),
        "|| true",
    )

    # ★ hazard 4: the job is reachable on `schedule` and its gating step is
    # not. This is the shape `gc-stress` actually has -- both matrix
    # invocations carry their own `if:` -- so a checker that stopped at the
    # job-level `if:` would bless a job whose subject never runs.
    expect(
        "step-level if excludes the main-line event",
        CLEAN.replace(
            "      - name: run it\n        run: ./scripts/thing.sh",
            "      - name: run it\n        if: github.event_name == 'pull_request'\n        run: ./scripts/thing.sh",
        ),
        "never runs its gating command on main-line code",
    )

    # ★ false-positive guard: `!= 'pull_request'` ADMITS schedule. Reading it
    # as an enumeration that omits `schedule` would condemn a working gate --
    # and this is the exact spelling of gc-stress's full-arm step.
    expect(
        "negated event condition is not an exclusion",
        CLEAN.replace(
            "      - name: run it\n        run: ./scripts/thing.sh",
            "      - name: run it\n        if: github.event_name != 'pull_request'\n        run: ./scripts/thing.sh",
        ),
        None,
    )

    # job-level concurrency cancels just as hard as workflow-level
    expect(
        "job-level cancel-in-progress",
        CLEAN.replace(
            "    runs-on: ubuntu-latest",
            "    concurrency:\n      group: g\n      cancel-in-progress: ${{ true }}\n    runs-on: ubuntu-latest",
            1,
        ),
        "cancel-in-progress",
    )

    # a missing job is a hard error, not a silent pass
    cases += 1
    got = check_gate(CLEAN, "nope", "fixture.yml")
    if not got or "not found" not in got[0]:
        failures.append(f"missing job: expected a not-found problem, got {got}")

    # ---- hazard 3 relapse: constant concurrency group on a scheduled run ----
    # (#7966) These exercise check_schedule_group, not check_gate, so they get
    # their own harness. The sabotage case is first: a checker that cannot fail
    # on the real shape is worth nothing, and CLEAN carries that exact shape.
    def expect_group(name: str, text: str, want_problem: bool):
        nonlocal cases
        cases += 1
        got = check_schedule_group(text, "fixture.yml")
        if want_problem and not got:
            failures.append(f"{name}: expected a constant-group problem, got none")
        if not want_problem and got:
            failures.append(f"{name}: expected clean, got {got}")

    # CLEAN is `group: x-${{ github.ref }}` with a schedule trigger -- constant
    # across scheduled runs, which is precisely the #7966 shape.
    expect_group("constant ref group under schedule", CLEAN, True)

    # The #7205 spelling that #7856 invalidated: guarded on `push`, so a
    # scheduled run falls through to the constant ref.
    expect_group(
        "push-guarded sha group under schedule",
        CLEAN.replace(
            "  group: x-${{ github.ref }}",
            "  group: x-${{ github.event_name == 'push' && github.sha || github.ref }}",
        ),
        True,
    )

    # The fix.
    expect_group(
        "run_id group under schedule",
        CLEAN.replace(
            "  group: x-${{ github.ref }}",
            "  group: x-${{ github.event_name == 'pull_request' && github.ref || github.run_id }}",
        ),
        False,
    )

    # No schedule trigger -> the hazard does not apply.
    expect_group(
        "constant group without a schedule trigger",
        CLEAN.replace("  schedule:\n    - cron: '0 4 * * *'", "  push:\n    tags: ['v*']"),
        False,
    )

    # No concurrency block at all -> nothing can supersede anything.
    expect_group(
        "schedule with no concurrency block",
        CLEAN.replace(
            "concurrency:\n  group: x-${{ github.ref }}\n"
            "  cancel-in-progress: ${{ github.event_name == 'pull_request' }}\n",
            "",
        ),
        False,
    )

    # A positive match is not a failure. With a large `$out`, however,
    # `grep -q` closes the pipe before echo finishes and `pipefail` reports
    # echo's SIGPIPE. This is the exact llvm-inprocess unit-gate relapse.
    cases += 1
    broken_pipe = CLEAN.replace(
        "        run: ./scripts/thing.sh",
        "        run: |\n"
        "          set -euo pipefail\n"
        "          echo \"$out\" | grep -q \"corpus_spike ... ok\"",
    )
    got = check_pipefail_early_exit_pipelines(broken_pipe, "fixture.yml")
    if not got or "SIGPIPE" not in got[0]:
        failures.append(f"pipefail grep-q SIGPIPE: expected a problem, got {got}")

    cases += 1
    fixed_pipe = broken_pipe.replace(
        'echo "$out" | grep -q "corpus_spike ... ok"',
        'grep -q "corpus_spike ... ok" <<<"$out"',
    )
    got = check_pipefail_early_exit_pipelines(fixed_pipe, "fixture.yml")
    if got:
        failures.append(f"pipefail here-string: expected clean, got {got}")

    if failures:
        for f in failures:
            print(f"SELF-TEST FAIL: {f}", file=sys.stderr)
        return 1
    print(f"gc_gate_wiring_check self-test: OK ({cases} cases)")
    return 0


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--self-test", action="store_true", help="check the checker, then exit")
    ap.add_argument("--list", action="store_true", help="describe the gates and exit")
    args = ap.parse_args()

    if args.self_test:
        return _self_test()

    if args.list:
        print("moving-GC gates checked for main-line reachability:\n")
        for wf, job, what in GATES:
            print(f"  {job:<22} {wf}\n{' ' * 26}{what}\n")
        print(
            "NOT checkable from the tree: branch protection's required-context\n"
            "list. None of these jobs is currently required, so a red or still-\n"
            "queued result does not block a merge (CLAUDE.md hazard 2)."
        )
        return 0

    problems: list[str] = []
    try:
        catalog = json.loads((REPO_ROOT / "scripts/ci/actions_catalog.json").read_text())
        gc = catalog["categories"]["gc"]
        source_to_parent = {m["file"]: gc["entrypoint"] for m in gc["modules"]}
    except (OSError, KeyError, json.JSONDecodeError) as exc:
        print(f"cannot load GC route catalog: {exc}", file=sys.stderr)
        return 1
    for wf, job, _ in GATES:
        basename = Path(wf).name
        if basename in source_to_parent:
            wf = str(Path(".github/workflows") / source_to_parent[basename])
            parent_text = (REPO_ROOT / wf).read_text(encoding="utf-8")
            module = next(m for m in gc["modules"] if m.get("file") == basename)
            if job == "gc-stress" or job == "gc-stress-shard":
                continue  # Existing CI core gate, not a child in the GC parent.
            job = f"{module['id']}__{job}"
            if not re.search(rf"^  {re.escape(job)}:\s*$", parent_text, re.M):
                problems.append(f"{wf}: GC caller `{job}` is missing")
                continue
            problems.extend(check_gate(parent_text, job, wf))
            result_body = job_body(parent_text, module["id"])
            result_needs = _block(result_body, "needs", 4)
            if not re.search(rf"^\s*- {re.escape(job)}\s*$", result_needs, re.M):
                problems.append(
                    f"{wf}: suite result `{module['id']}` does not fan in `{job}`"
                )
            if not any(c.get("file") == basename for c in gc["modules"]):
                problems.append(f"{wf}: catalog does not route {basename}")
                continue
            # The source workflow is gone; its jobs are inline and the suite
            # schedule lives on the category workflow. Verify the route remains.
            from actions_plan import select
            crons = [t["cron"] for m in gc["modules"] for t in m.get("original_events", {}).get("schedule", [])]
            if crons and not all(
                select("gc", "schedule", {"schedule": cron}, catalog=catalog)["plan"]
                for cron in crons
            ):
                problems.append("gc.yml: invalid GC cron route")
            continue
        path = REPO_ROOT / wf
        if not path.exists():
            problems.append(f"{wf}: missing — a GC gate workflow was deleted")
            continue
        problems.extend(check_gate(path.read_text(encoding="utf-8"), job, wf))

    # The constant-group hazard is not specific to the GC gates -- it hits any
    # scheduled workflow, and it took out `gate-freshness` (the alarm) too. So
    # this arm sweeps every workflow file rather than just GATES.
    wf_dir = REPO_ROOT / ".github" / "workflows"
    scanned = 0
    for path in sorted(wf_dir.glob("*.yml")):
        scanned += 1
        text = path.read_text(encoding="utf-8")
        problems.extend(check_schedule_group(text, path.name))
        problems.extend(check_pipefail_early_exit_pipelines(text, path.name))

    if problems:
        print("GC GATE WIRING: one or more gates cannot fail where it matters.\n", file=sys.stderr)
        for p in problems:
            print(f"  - {p}", file=sys.stderr)
        print(
            "\nSee CLAUDE.md, 'Four ways a gate can be unable to fail'.",
            file=sys.stderr,
        )
        return 1

    print(
        f"GC gate wiring OK ({len(GATES)} gates main-line-reachable and able to "
        f"fail; {scanned} workflows checked for constant scheduled-run "
        f"concurrency groups)"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
