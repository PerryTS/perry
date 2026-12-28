# CI gate scheduling: why the heavy gates sweep `main` instead of gating every merge

This page explains one deliberate choice: **the expensive post-merge gates run on a
staggered six-hourly schedule against `main`, not once per merge.** Their
pull-request arm is untouched — every PR is still measured before it can merge.

If you are about to "fix" one of those workflows by putting `push: branches: [main]`
back, read this first. That trigger is what broke them.

## The failure: starvation (#7856)

On 2026-08-11, **every** heavy gate in this repo had produced zero results on `main`
for over two days. They were not failing and not cancelled. They never reached a
runner.

The measurement that matters is not "macOS is slow". It is the ratio between how
many jobs a merge enqueues and how many the repo can run at once:

| quantity | measured 2026-08-11 15:07 UTC |
|---|--:|
| workflow runs created that day (by 15:07) | **600** (392 `pull_request` + 208 `push`) |
| pushes to `main` per day | **10** (08-09) → **32** (08-10) → **58** (08-11) |
| workflows triggering on `push: main` | **14**, totalling ~**29 jobs per merge** |
| jobs running repo-wide, right then | **9** (6 `ubuntu-latest`, 3 `macos-14`) |
| runs queued repo-wide, right then | **100+** |
| `gc-ratchet` `main` runs queued, of its last 25 | **22**, oldest waiting **9h18m** |
| `gc-ratchet` last successful `main` run | **2026-08-09**, two days earlier |

Reproduce the core of it with:

```bash
# What is actually running, repo-wide, at the job level:
gh api "repos/PerryTS/perry/actions/runs?status=in_progress&per_page=100" \
  -q '.workflow_runs[].id' \
| while read id; do
    gh api "repos/PerryTS/perry/actions/runs/$id/jobs?per_page=100" \
      -q '.jobs[] | select(.status=="in_progress") | (.labels|join(","))'
  done | sort | uniq -c

# How deep the queue is, and on which pools:
gh api "repos/PerryTS/perry/actions/runs?per_page=100" -q '.workflow_runs[].id' \
| while read id; do
    gh api "repos/PerryTS/perry/actions/runs/$id/jobs?per_page=100" \
      -q '.jobs[] | select(.status=="queued") | (.labels|join(","))'
  done | sort | uniq -c
```

Demand outran drain, the queue grew without bound, and the oldest entries — the
`main` runs, which are exactly the ones that gate nothing and therefore nobody is
watching — aged out.

## What this is NOT

**It is not the concurrency bug, and it is not macOS runner availability.** Both
were the obvious reading, and both are wrong. Getting this right matters, because
each wrong reading has a "fix" that would make things worse.

**Not the concurrency block — *as it stood in #7856*.** `gc-ratchet.yml`'s
`concurrency:` comment records two prior attempts (#7205): a shared group with
unconditional `cancel-in-progress` cancelled three consecutive `main` runs, and
scoping `cancel-in-progress` to pull requests did not fix it either, because GitHub
allows at most one *pending* run per group. Keying the group on `github.sha` for push
events **did** fix cancellation. The failure mode simply moved: runs stopped
cancelling each other and started queueing forever instead.

> **⚠️ SUPERSEDED BY #7966 — this paragraph used to end "Those blocks are correct. Do
> not 'fix' them again." That sentence was true when written and false three days
> later, and it is exactly the sentence that would send the next reader past the real
> bug.**
>
> The `github.sha` arm is guarded on `github.event_name == 'push'`. #7856 — the change
> this very document describes — moved the main-line arm from `push: branches: [main]`
> to `schedule:`. The guard stopped matching, the expression fell through to
> `github.ref` (constant `refs/heads/main`), and **#7205 came straight back on the arm
> #7856 created.** Measured 2026-08-12, identically on all ten gates: oldest run
> `queued` holding the group, the next two `cancelled` with `jobs: 0`, newest
> `pending`. `gate-freshness` itself was cancelled the same way.
>
> Groups are now keyed on `github.run_id` for every non-pull-request event, which is
> the only context value unconditionally distinct across scheduled runs.
> `scripts/ci/gc_gate_wiring_check.py` (in the required `lint` context) now rejects a
> `schedule:` workflow whose concurrency group lacks `github.run_id`, so this cannot
> relapse a fourth time silently.
>
> **The lesson is about the sentence, not the YAML.** "Do not fix this again" is a
> claim about the future, and a scheduling change three days later invalidated it. A
> repaired invariant should be written down as an *executable check*, not as an
> instruction to the next human to stop looking.

**Not macOS capacity.** This was the natural inference — the gates that went dark
are the macOS ones — but the job-level numbers refute it. At the moment of
measurement the queue held **45 `ubuntu-latest` jobs against 14 `macos-14` jobs**,
and `zizmor` (`ubuntu-latest`) was queued in the very same second as `gc-ratchet`
(`macos-14`). Ubuntu was starved harder in absolute terms.

Two specific claims in #7856 do not survive checking, and are recorded here so the
next person does not re-derive them:

- **`gc-root-dominance` does not run on `ubuntu-latest`.** It runs `macos-14`, in
  two jobs. Its healthy-looking run count was pull-request runs, which drain because
  they supersede each other; its `main` arm was queued like all the others. The
  ubuntu-vs-macOS contrast that localised the problem to macOS was comparing a PR
  arm against a `main` arm, not Linux against Darwin.
- **Moving `gc-ratchet` to Linux is not available as a remedy.** Its baseline is
  captured under the `darwin-arm64` platform key and the checker *refuses* a
  platform mismatch rather than comparing numbers that are not comparable. Moving it
  would turn the gate red, not relieve it. `tls-budget`'s macOS arm is likewise
  irreducible: `_tlv_get_addr` is a Mach-O artefact and the measurement does not
  exist elsewhere.

The consequence of both corrections is the same: **rebalancing pools cannot help.**
Only reducing total job demand can. That is what this change does.

## The change

For ten heavy gates, the post-merge arm became a staggered six-hourly sweep plus
release tags:

```yaml
on:
  pull_request:          # unchanged — every PR is still measured
  schedule:
    - cron: "7 */6 * * *"   # staggered; see the table below
  push:
    tags: ["v*"]         # releases stay individually gated
  workflow_dispatch:
```

Cron minutes are staggered so the ten do not re-create the thundering herd they were
meant to relieve, and none sits at `:00`, where GitHub's scheduler is most contended
and most likely to delay a run:

| workflow | cron | runner of the heavy job |
|---|---|---|
| `gc-ratchet` | `7 */6 * * *` | `macos-14` |
| `gc-moving-witnesses` | `12 */6 * * *` | `ubuntu-latest` |
| `gc-root-dominance` | `17 */6 * * *` | `macos-14` (×2) |
| `auto-opt-app-patterns` | `22 */6 * * *` | `ubuntu-latest` |
| `tls-budget` | `27 */6 * * *` | `macos-14` |
| `eh-transport` | `32 */6 * * *` | `macos-15` |
| `gc-native-roots` | `37 */6 * * *` | matrix |
| `llvm-inprocess` | `42 */6 * * *` | `macos-15` |
| `gc-ptr-shape-off-witness` | `47 */6 * * *` | `ubuntu-latest` |
| `gc-parse-churn-gate` | `57 */6 * * *` | `ubuntu-latest` |

That removes **19 jobs from every merge** (counting matrix expansion). At the cadence
measured above that is ~1,100 job-starts/day of demand replaced by ~76 — a **93% cut
on this slice**, which is what lets the remaining queue drain.

### What was deliberately left alone

- **`security-audit`** is a *required* status context and stays on every merge.
- **`zizmor`** and **`cache-warm`** are single cheap ubuntu jobs; `cache-warm` is
  what makes everything else fast.
- **`container-tests`** (6 jobs on every merge, ~350 job-starts/day) is the
  next-largest lever but is not a GC gate; left for a maintainer decision.
- **Every gate's actual content** — no probe, threshold, baseline, or matrix cell
  was touched. This change alters *when* the post-merge arm runs, nothing else.
- **The in-job relevance filters** were left where they are. Hoisting them to
  `on.pull_request.paths` would save PR-side slots, but a path-filtered workflow
  reports *no* status rather than a passing one, which can wedge a required context.
  Not worth the risk here.

> **Superseded for the PR arm (2026-08-16, CI tiers).** The PR arm of every gate
> in the table above is now **opt-in via the `run-extended-tests` label** — an
> unlabelled PR still gets a run, but every job in it is skipped at the job level
> (`if:`), which costs no runner slot and cannot wedge anything because none of
> these is a required context (the only required context is `test.yml`'s
> `pr-gate`). The six-hourly `main` sweeps, the tag arms and `gate-freshness` are
> unchanged. Rationale and the measured numbers: [CI tiers](ci-tiers.md).

### The cost, stated plainly

**Attribution latency.** A regression that slips past the PR arm used to be pinned
to one commit; now the next sweep names it against a window of commits. Each sweep
prints the SHA it tested, so the window is `previous sweep SHA .. this sweep SHA` —
bisect within that. In exchange the gate produces an answer at all, which for the
two days before this change it did not. Four completed runs a day beat 58 that never
start.

## Staleness alerting

The starvation was silent *by construction*: an empty result set looks exactly like
a healthy one nobody checked. Rescheduling the gates does not fix that — a cron that
silently stops firing fails the same way.

`gate-freshness.yml` runs every two hours on `ubuntu-latest` and calls
`scripts/ci/check_gate_freshness.py`, which asks the Actions API for each gate's most
recent **completed** non-PR result on the default branch and fails when it is older
than that gate's budget in `scripts/ci/gate_freshness.json`. Age starts when the result
completed, not when the run joined the queue. A completed failure counts as execution
evidence here and remains red in its own workflow; treating it as starvation too
conflates two diagnoses. On failure the checker opens — or updates, never duplicates
— a single sticky issue, and closes it once every gate is fresh again.

Reusable workflows do not get a separate Actions run: their jobs belong to the
caller. The `security-audit.yml` manifest entry therefore reads `test.yml` runs and
requires all five `security-audit / ...` jobs to complete. A caller that fails in an
unrelated job is still fresh security-audit evidence; a caller that skips even one of
the five is not.

```bash
python3 scripts/ci/check_gate_freshness.py --self-test   # proves it can still fail
python3 scripts/ci/check_gate_freshness.py --dry-run     # real API, no issue writes
```

Budgets are the schedule interval plus headroom for a 90-minute job and a queue that
is still draining. A gate whose budget you have to keep raising is a gate that is
still starving; raise the *capacity* or lower the *demand* instead.

**The checker is sabotage-tested, not merely exercised.** `--self-test` plants a
stale gate, a fresh gate, a recent failed result, a gate with no completed result,
queued/in-progress/cancelled runs, and a gate whose only recent results are
`pull_request` runs (the exact shape that made `gc-root-dominance` look healthy while
its `main` arm was dark), and asserts the verdict for each. A green `--self-test`
means the detector works, not that nothing was tried.

## A completed red gate must create work (#9830)

Fresh execution is only half of the contract. A scheduled gate can run, fail
correctly, and stay red in the Actions list without anyone owning the failure.
`gate-failure-watch.yml` observes the completed post-merge workflows in
`scripts/ci/gate_failure_watch.json` and maintains one issue per failing workflow.
The issue records the run URL, head SHA, failed job/step rows, the rows added or
removed since the previous failure, and the last green main SHA. Repeated failures
update the same issue; the next green run comments and closes it.

The observer accepts scheduled and main-branch dispatch runs, main pushes, and
release-tag pushes. It ignores pull-request and feature-branch runs. Its
`workflow_run` job has `issues: write`, so it always checks out the trusted `main`
copy of the script; pull requests run only the offline self-test and configuration
check with read-only permissions.

When adding or renaming a post-merge gate, update `gate_failure_watch.json` and the
observer's `workflow_run.workflows` list together. The configuration check also
requires every workflow tracked by `gate_freshness.json` to be watched or explicitly
excluded with a reason.

For every gate, ask: if this fails on `main` tonight, who finds out, and how? A run
visible only in the Actions list has no owner.

## The queue in front of the schedule (#7966)

A six-hourly sweep only helps if the queue drains faster than six hours. On
2026-08-12 it did not, and the reason was not the gates:

| metric | value |
|---|---|
| queued runs | 1,529 |
| concurrent runs observed | 12–14 |
| queued by event | 794 `pull_request`, 181 `push`, 19 `schedule` |
| distinct head branches among queued PR runs | 63 |
| **branches that still existed** | **2** |

GitHub does not reliably cancel a queued run when its pull request merges and the
branch auto-deletes. Perry squash-merges, auto-deletes branches, and fans each PR out
to ~11 workflows, so roughly **790 runs — 51% of the entire queue — were work for
already-merged PRs**, holding runner slots ahead of ten `main` gates that had not
completed in 32+ hours. No amount of scheduling cadence recovers from that; the
garbage has to be removed.

`ci-queue-reaper.yml` runs `scripts/ci/reap_stale_ci_runs.py` every 30 minutes. It
cancels a run only when all of these hold: `event == "pull_request"`, `status ==
"queued"`, and the head branch has **no open pull request**. A `push`, `schedule`,
tag or `workflow_dispatch` run is therefore structurally out of reach, and an
in-flight run is left alone because it has already consumed the scarce thing. The
predicate keys on open PRs rather than on branch existence, which is what keeps fork
PRs safe — a fork's head branch never appears in this repo's refs.

**It cannot bootstrap.** The reaper queues like everything else, so it will not dig
the repo out of an already-saturated queue. The first drain is a manual
`python3 scripts/ci/reap_stale_ci_runs.py --apply` (dry run is the default); the
schedule keeps it clear afterwards.

## Why "the gate was dark" is not the same as "the gate would have caught it"

#7966 landed alongside #7965, a 2.2–4.8× regression that reached `main` while
`gc-ratchet` was dark. The tempting conclusion — the dark gate let it through — does
not survive checking, and recording why matters more than the incident:

- `gc-ratchet`'s gating metrics were then heap/cycle/copy/promote/freed counts (since
  #17253 only `heap_used_bytes` gates; the counters are informational). **There is
  no full-mark-sweep or major-cycle count**, and the counter that actually found
  #7965 (`collection_kind: "full"` going 0 → 2) is not one of them. No gate in the
  repo ratchets a collection-*kind* count.
- The two dimensions that did move — wall time and RSS — are explicitly
  `"gating": false` in the `shared_ci` profile CI runs, with the rationale recorded
  in `tolerances.json`. They gate only under `pinned_host`, which CI never uses.
- The workloads that showed it (`retain`, `deeplist`, …) are the gc-handoff corpus,
  not `gc-ratchet`'s fixed 14 probes.

So the human counter census was not a lucky substitute for a starved gate; **it was
the only instrument that covered that dimension at all.** Restoring gate freshness
does not close #7965's third ask, and a freshness dashboard that is entirely green
would still not have caught it.


## GitHub Actions category runs

The Actions sidebar is organized around these entrypoints: `CI`, `GC`, `Compiler and Runtime`, `Compatibility`, `Integration`, `Performance`, `Documentation`, `Publish to npm / GitHub Release`, `Publish to npm / Hono Server`, and `Maintenance`. Category runs expose each selected workflow as a nested job. Their schedules remain staggered and unchanged; the router selects only the suite that owns the fired cron.

Use the **Run workflow** suite selector for focused manual runs. For example, choose `suite=gc-root-dominance` on **GC**, `suite=node-core-subset` on **Compatibility**, or `suite=simctl-tests` on **Integration**. Choose `suite=all` only when the full category is intended. CI defaults to `suite=core`; select an auxiliary suite such as `coverage` or `security-audit` to run it without the protected core gate. Maintenance defaults to offline validation; choose a live maintenance suite only when its effects are intended.

Release automation continues to dispatch the full CI tier and waits for the selected nested simulator job in the Integration run. The parent run may contain unrelated skipped or failed siblings; release gating follows the required subject job.
