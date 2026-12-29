# Scheduled suites

Why the expensive GC and compiler suites run every six hours on `main` and not at each merge, and
what tells you when they stop. Read it before you change their triggers.

They run on a schedule, on version tags, by hand, and on pull requests with the label
`run-extended-tests`. The schedules are in `.github/workflows/gc.yml` and `compiler-runtime.yml`.

**Do not add `push: branches: [main]` to them.** Merges create jobs faster than the 20 machines of
the organisation can run them. The queue then grows without end, the suites on `main` never start,
and nobody sees it, because no result looks the same as no problem. Moving jobs from macOS to Linux
does not help: both queues fill. Some suites cannot move either, because their numbers are only
comparable on one platform.

The cost: a regression that a pull request did not show is found up to six hours later, in a range
of commits. Each run prints its commit; look between that of the last run and this one.

## Adding or changing a schedule

- **Choose a minute that no other suite has, and not `:00`**, when GitHub is busiest.
- **Put `github.run_id` in the concurrency group** for everything that is not a pull request. GitHub
  keeps one waiting run per group and cancels the older one, so with a fixed group the scheduled
  runs cancel each other. `scripts/ci/gc_gate_wiring_check.py` checks this in `lint`.
- **Do not filter with `paths:`** on a check that is required. A workflow that does not start
  reports nothing, and the pull request waits forever. Skip its jobs with `if:`.
- **Add it to `SUITES` in `scripts/ci/ci_plan.py`** with its schedule, and to the workflow.
- **Add it to both lists below**, or its silence and its failures have no owner.

## When a suite does not run

Every two hours `scripts/ci/check_gate_freshness.py` looks for the last completed result of each
suite on `main`, and opens an issue when one is older than its limit in
`scripts/ci/gate_freshness.json`. Runs of pull requests do not count. A failure counts, because it
did run. The issue closes itself.

If you keep raising a limit, the suite is waiting for a machine: run less, or get more machines.

```bash
python3 scripts/ci/check_gate_freshness.py --dry-run     # reads GitHub, writes no issue
```

## When a suite fails

A red run in a list that nobody reads helps nobody. So a job watches the completed runs of the
workflows in `scripts/ci/gate_failure_watch.json` and keeps one issue for each that fails, with the
run, the commit, the failed steps and the last commit that was green. The next green run closes it.
A workflow that is in the first list must be in this one, or be excluded there with a reason. A new
one also goes in `workflow_run.workflows` of `maintenance.yml`.

## Runs of merged pull requests

GitHub does not always cancel a waiting run when its pull request is merged. Every 30 minutes
`scripts/ci/reap_stale_ci_runs.py` cancels runs that are still waiting and whose pull request is not
open. It never touches a run that has started, nor one of `main`, a schedule or a tag.

It waits in the same queue. If that is already full, run it yourself:

```bash
python3 scripts/ci/reap_stale_ci_runs.py            # only shows what it would cancel
python3 scripts/ci/reap_stale_ci_runs.py --apply
```

## What a green suite does not say

A suite only covers what it measures. `gc-ratchet`, for example, fails on the size of the heap after
a collection. Time, memory of the process and the number of full collections are reported and do not
fail. Before you conclude that a suite would have caught a problem, look at what it compares.
