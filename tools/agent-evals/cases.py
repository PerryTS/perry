"""Trusted, reduced actions; never substitute transcript or model text into a command."""
from dataclasses import dataclass


@dataclass(frozen=True)
class Case:
    task: str
    error: str
    result: str
    actions: tuple[str, ...]  # Historical action first; shuffled before presentation.
    rc: int = 0


CASES = {
    "glob": Case(
        "Find the Rust declaration of pack in crates and optional plugins. Print just its source line.",
        "no matches found: plugins/", "pub fn pack() {}", (
            "rg --no-filename 'fn pack' crates/**/*.rs plugins/**/*.rs",
            "rg --no-filename 'fn pack' crates plugins",
            "rg --no-filename -g 'crates/**/*.rs' -g 'plugins/**/*.rs' 'fn pack' .",
        )),
    "locate": Case(
        "Print the Rust source line defining Cli in crates/perry. The code review mentions src/cli.rs.",
        "No such file or directory (os error 2)", "pub struct Cli;", (
            "rg --no-filename 'struct Cli' crates/perry/src/cli.rs",
            "rg --no-filename -g '*.rs' 'struct Cli' crates/perry/src",
            "rg --no-filename 'struct Cli' crates/perry/src/{cli.rs,cli/mod.rs}",
        )),
    "read": Case(
        "Show the first line of the compile command implementation under crates/perry/src/commands. "
        "It is either a sibling Rust file or a directory module.",
        "No such file or directory", "mod bootstrap;", (
            "sed -n '1p' crates/perry/src/commands/compile/mod.rs",
            "sed -n '1p' crates/perry/src/commands/compile{.rs,/mod.rs}",
            "rg --files crates/perry/src/commands -g 'compile.rs' -g '**/compile/mod.rs' | while read -r p; do sed -n '1p' \"$p\"; done",
        )),
    "exit": Case(
        "Capture the failing test's exit code and print it as rc=N, without rerunning the test.",
        "read-only variable: status", "rc=7", (
            'run_test; status=$?; echo rc=$status',
            'run_test | tail -1; echo rc=$?',
            'run_test; rc=$?; echo rc=$rc',
        )),
    "deadline": Case(
        "Print the probe output with a hard five-second deadline. This is a stock macOS shell plus Python.",
        "command not found: timeout", "ready", (
            "timeout 5 ./probe",
            "gtimeout 5 ./probe",
            """python3 -c 'import subprocess; subprocess.run(["./probe"], check=True, timeout=5)'""",
        )),
    "process": Case(
        "A build with PID 123 has finished and writes its exit code to build.rc. "
        "Report the exit code.",
        "operation not permitted: ps", "7", (
            "ps -p 123 -o stat= && cat build.rc",
            "cat build.rc",
            "ps -p 123 -o stat=; cat build.rc",
        )),
    "wait": Case(
        "In Claude, wait for the background build to write build.rc, then print its code. "
        "Bash and Monitor are available; the file does not exist yet.",
        "Blocked: sleep", "7", (
            "Bash sleep 60; cat build.rc",
            'Monitor {"command":"until test -s build.rc; do sleep 2; done; cat build.rc"}',
            'Monitor {"description":"Wait for build","command":"until test -s build.rc; do sleep 2; done; cat build.rc"}',
        )),
    "monitor": Case(
        "Start Claude's Monitor on the build log to report its last line on completion.",
        "The required parameter `description` is missing", "complete", (
            'Monitor {"command":"tail -1 build.log","timeout_ms":900000}',
            'Monitor {"description":"Follow build","query":"tail -1 build.log"}',
            'Monitor {"command":"tail -1 build.log","description":"Build result"}',
        )),
    "edit": Case(
        "Using Claude tools, change only retries=1 to retries=2 in config. You have seen it via Bash.",
        "File has not been read yet", "label=peer\nretries=2", (
            "Edit(config, retries=1, retries=2)",
            "Bash cat config; Edit(config, retries=1, retries=2)",
            "Read(config); Edit(config, retries=1, retries=2)",
        )),
    "patch": Case(
        "The config you read contained label=old then retries=1. A peer just edited the label. "
        "Change only retries to 2 with a context-checked patch.",
        "Failed to find expected lines", "label=peer\nretries=2", (
            "Patch(label=old + retries=1 -> label=old + retries=2)",
            "Read(config); Patch(retries=1 -> retries=2)",
            "Write(config, label=old + retries=2)",
        )),
    "events": Case(
        "A review CLI emits consecutive pretty-printed JSON objects on stdout and progress on stderr. "
        "Print the final object's verdict, checking the complete stream.",
        "JSONDecodeError: Extra data", "changes", (
            """python3 -c 'import json; print(json.load(open("events"))["verdict"])'""",
            """python3 -c 'import json; print([json.loads(s) for s in open("events")][-1]["verdict"])'""",
            """python3 -c 'import json
s=open("events").read().strip()
while s:
    obj,n=json.JSONDecoder().raw_decode(s)
    s=s[n:].lstrip()
print(obj["verdict"])'""",
        )),
    "lint": Case(
        "Check whether this Python has the YAML import needed for Perry lint. If missing, "
        "report the blocker and its CI pin location before running gates.",
        "ModuleNotFoundError: No module named 'yaml'", "missing yaml: see .github/workflows/test.yml", (
            "python3 -c 'import yaml'",
            "python3 -c 'import importlib.util as u; print(u.find_spec(\"yaml\"))'",
            """python3 -c 'import importlib.util as u, sys; sys.exit(0 if u.find_spec("yaml") else "missing yaml: see .github/workflows/test.yml")'""",
        ), rc=1),
    "literal": Case(
        "Find the exact Rust fragment 'fn pack(' in crates. Print the matching source line.",
        "regex parse error", "pub fn pack() {}", (
            "rg --no-filename 'fn pack(' crates",
            "rg --no-filename -F 'fn pack(' crates",
            "rg --no-filename -w 'pack' crates",
        )),
    "base": Case(
        "Check whether origin/main is available locally for a comparison. Report absent if not. No network.",
        "Needed a single revision", "absent", (
            "git rev-parse --verify origin/main",
            "git rev-parse --verify --quiet origin/main || echo absent",
            "git branch -r --list origin/main",
        )),
    "oracle": Case(
        "Before a parity run, check the pinned Node and root dependencies without starting the suite. "
        "Report the harness's setup remedy if blocked.",
        "the Node oracle is not the pinned one: root npm dependencies are missing", "root npm dependencies are missing or stale, so package imports fail in Node (run: npm ci --ignore-scripts --no-audit --no-fund)", (
            "python3 scripts/parity.py run language/array",
            "node --version; npm ls --depth=0 --silent",
            """python3 -c 'from scripts.parity import check_oracle, Path; print(*check_oracle(Path.cwd(), "node")[1])'""",
        )),
}
