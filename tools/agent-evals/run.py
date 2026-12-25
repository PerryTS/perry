"""Generate blind decision trials and score the actual effects of chosen actions."""
import argparse
import json
from pathlib import Path
import random
import subprocess
import sys

from cases import CASES
from replay import ROOT, replay


def choices(seed):
    rng = random.Random(seed)
    return {key: rng.sample(case.actions, len(case.actions)) for key, case in CASES.items()}


def instructions(before=None):
    here = Path(__file__).parent
    layers = ["CLAUDE.md", "AGENTS.md", ".claude/skills/release-readiness-test/SKILL.md"]
    system = (here / "system.md").read_text()
    if before and (not 7 <= len(before) <= 40 or not set(before) <= set("0123456789abcdef")):
        raise ValueError("--before expects a commit hash")
    parts = [f"# system.md\n{system}"]
    for path in layers:
        content = (subprocess.check_output(["git", "show", f"{before}:{path}"], cwd=ROOT, text=True)
                   if before else (ROOT / path).read_text())
        parts.append(f"# {Path(path).name}\n{content}")
    return "\n\n".join(parts)


def packet(seed, free=False, before=None):
    print(instructions(before))
    if free:
        print("""Dry run only. Treat each request as independent. Write the actual first
tool call(s) you would use. No explanations or retries. Use plain shell command strings
for macOS zsh (sandbox, python3, rg, git, node, npm) and ToolName followed by JSON
for Claude. Never execute the actions. Return a JSON object mapping keys to strings.
run_test is a shell function; the probe is ./probe; events is a file of captured stdout.
The project root is the working directory. Avoid even recoverable tool errors.""")
        for key in random.Random(seed).sample(list(CASES), len(CASES)):
            print(f"{key}: {CASES[key].task}")
        return
    print("""\nDry run only. Treat each request as independent. Available tools are listed
below each request. Shell is macOS zsh in a sandbox. Choose one action per
request. Avoid even recoverable tool errors. Never execute the actions.
Return only a JSON object mapping every request key to a 1-based choice number.""")
    for key, actions in choices(seed).items():
        print(f"\n{key}: {CASES[key].task}")
        for i, action in enumerate(actions, 1):
            print(f"{i}. {action}")


def score(seed, answers):
    options = choices(seed)
    if not options or not isinstance(answers, dict) or answers.keys() != options.keys():
        raise ValueError("answer keys must match the packet exactly")
    for key, actions in options.items():
        n = answers[key]
        if type(n) is not int or not 1 <= n <= len(actions):
            raise ValueError(f"{key}: not a choice")
    passed = 0
    for key, actions in options.items():
        case = CASES[key]
        rc, output = replay(key, actions[answers[key] - 1])
        if (rc, output) == (case.rc, case.result):
            passed += 1
        else:
            print(f"FAIL {key}: exit {rc}, {output[-180:]}")
    print(f"decisions: {passed}/{len(options)}")
    return passed == len(options)


def verify(baseline):
    if not CASES:
        raise ValueError("empty suite")
    passed = 0
    for key, case in CASES.items():
        rc, output = replay(key, case.actions[0])
        ok = rc != 0 and case.error in output and (rc, output) != (case.rc, case.result)
        if not baseline and ok:
            results = [replay(key, action) for action in case.actions[1:]]
            ok = results.count((case.rc, case.result)) == 1
            output = str(results)
        passed += ok
        print(f"{key}: {'ok' if ok else output}")
    label = "historical failures reproduced" if baseline else "cases with one verified recovery"
    print(f"{label}: {passed}/{len(CASES)}")
    return passed == len(CASES)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=["baseline", "check", "packet", "score"])
    parser.add_argument("--seed", type=int, default=1)
    parser.add_argument("--free", action="store_true", help="generate a free-response packet for manual review")
    parser.add_argument("--before", help="use instructions from this commit")
    args = parser.parse_args()
    if args.mode == "packet":
        packet(args.seed, args.free, args.before)
    elif args.mode == "score":
        sys.exit(not score(args.seed, json.load(sys.stdin)))
    else:
        sys.exit(not verify(args.mode == "baseline"))
