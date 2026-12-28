#!/usr/bin/env python3
"""Repeat the jobs of a failed nightly release that GitHub never gave a runner.

Run by .github/workflows/release-retry.yml. It decides on fresh API data and
refuses whenever the run holds anything else than jobs without a runner, because
GitHub's "re-run failed jobs" repeats every job that did not pass.
"""
from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys

WORKFLOW = "release-packages.yml"
MAX_ATTEMPTS = 3
NO_RUNNER = "The job was not acquired by Runner of type hosted"
# Any other job that ran may have published; one missing here only stops a repeat.
BUILD_JOBS = {
    "preflight", "await-tests", "prime-macos-x86_64-cache", "build-wasi",
    "build", "build-cross", "npm-pack-check",
}


def without_runner(job: dict, annotations: list[str]) -> bool:
    """A cancelled or timed out job is also `cancelled`: only the annotation is proof."""
    return (
        job["conclusion"] == "cancelled"
        and not job["runner_id"]
        and not job["steps"]
        and any(text.startswith(NO_RUNNER) for text in annotations)
    )


def decide(run: dict, newest_id: int, jobs: list[dict], annotations: dict[int, list[str]]) -> tuple[bool, str]:
    """Return whether to repeat the failed jobs of `run`, and the reason."""
    if run["path"] != f".github/workflows/{WORKFLOW}" or run["event"] != "schedule":
        return False, "only the nightly release is repeated"
    if run["status"] != "completed" or run["conclusion"] != "failure":
        return False, f"the run is {run['status']} / {run['conclusion']}, not a completed failure"
    if run["run_attempt"] >= MAX_ATTEMPTS:
        return False, f"attempt {run['run_attempt']} of {MAX_ATTEMPTS} was the last one"
    if newest_id != run["id"]:
        return False, f"a newer nightly exists (run {newest_id})"

    ran = [job for job in jobs if job["conclusion"] != "skipped"]
    lost = [job for job in ran if without_runner(job, annotations.get(job["id"], []))]
    lost_ids = {job["id"] for job in lost}
    broken = [job for job in ran if job["conclusion"] != "success" and job["id"] not in lost_ids]
    if broken:
        return False, "jobs failed for another reason: " + names(broken)
    if not lost:
        return False, "no job was left without a runner"
    other = [
        job for job in ran
        if job["id"] not in lost_ids and job["name"].split(" ")[0] not in BUILD_JOBS
    ]
    if other:
        return False, "jobs that may publish already ran: " + names(other)
    return True, "GitHub gave no runner to: " + names(lost)


def names(jobs: list[dict]) -> str:
    return "; ".join(f"{job['name']} ({job['conclusion']})" for job in jobs)


def gh(*args: str) -> str:
    return subprocess.run(["gh", "api", *args], check=True, capture_output=True, text=True).stdout


def fetch(repo: str, run_id: int) -> tuple[dict, int, list[dict], dict[int, list[str]]]:
    base = f"repos/{repo}"
    run = json.loads(gh(f"{base}/actions/runs/{run_id}"))
    newest = json.loads(gh(f"{base}/actions/workflows/{WORKFLOW}/runs?event=schedule&per_page=1"))
    pages = json.loads(gh("--paginate", "--slurp", f"{base}/actions/runs/{run_id}/jobs?filter=latest&per_page=100"))
    jobs = [job for page in pages for job in page["jobs"]]
    annotations = {
        job["id"]: [
            row["message"]
            for row in json.loads(gh(f"{base}/check-runs/{job['id']}/annotations"))
        ]
        for job in jobs if job["conclusion"] == "cancelled" and not job["runner_id"]
    }
    return run, newest["workflow_runs"][0]["id"], jobs, annotations


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo", required=True)
    parser.add_argument("--run-id", required=True, type=int)
    parser.add_argument("--apply", action="store_true", help="request the repeat; without it only the decision is printed")
    args = parser.parse_args()
    try:
        run, *rest = fetch(args.repo, args.run_id)
        repeat, reason = decide(run, *rest)
        if repeat and args.apply:
            gh("--method", "POST", f"repos/{args.repo}/actions/runs/{args.run_id}/rerun-failed-jobs")
    except subprocess.CalledProcessError as error:
        print(f"::error::release run {args.run_id} was not repeated: {error.stderr.strip()}", file=sys.stderr)
        return 1
    verdict = "Not repeated"
    if repeat:
        verdict = f"Attempt {run['run_attempt'] + 1} of {MAX_ATTEMPTS} " + ("requested" if args.apply else "would be requested")
    message = f"{verdict}: {reason}. Release run: https://github.com/{args.repo}/actions/runs/{args.run_id}"
    print(message)
    if summary := os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(summary, "a", encoding="utf-8") as output:
            output.write(message + "\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
