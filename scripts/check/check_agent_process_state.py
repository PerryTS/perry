#!/usr/bin/env python3
"""Gate: program-visible process state goes through `perry_runtime::agent_state`.

A program embedded as one agent of a host process (`perry_embedded_agent_run_v2`)
must never read or change the host's current directory, environment block or
standard streams. `agent_state` is the single owner of that state; with no agent
configuration it falls back to the OS, so stock executables are unchanged.

This gate rejects, outside `agent_state/` and outside test code:
  * std::env::current_dir / set_current_dir
  * std::env::var / var_os / vars / vars_os / set_var / remove_var, except
    reads of Perry's own tuning switches (a `"PERRY_...` literal on the line)
  * std::io::stdout() / stderr() / stdin()
unless the site is listed in scripts/check/baselines/agent_process_state_allowlist.txt
(`<path>|<substring of the line>|<reason>`), which also fails when an entry no
longer matches anything (so the list only shrinks).

usage: python3 scripts/check/check_agent_process_state.py [--list]
"""
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SCAN = ["crates/perry-runtime/src", "crates/perry-stdlib/src"] + [
    f"crates/{name}/src" for name in ("perry-ext-http", "perry-ext-net", "perry-ext-ws", "perry-ext-zlib", "perry-ext-undici")
]
ALLOWLIST = ROOT / "scripts/check/baselines" / "agent_process_state_allowlist.txt"

PATTERNS = [
    ("cwd", re.compile(r"std::env::(current_dir|set_current_dir)\s*\(")),
    ("env", re.compile(r"std::env::(var|var_os|vars|vars_os|set_var|remove_var)\s*\(")),
    ("stdio", re.compile(r"(?<![\w:])(std::)?io::(stdout|stderr|stdin)\s*\(\s*\)")),
]
TEST_MODULE = re.compile(r"^\s*#\[cfg\((all\()?test")


def production_lines(path: Path):
    """(line number, text) of the file's non-test code."""
    lines = path.read_text(encoding="utf-8", errors="replace").splitlines()
    skip_depth = None
    depth = 0
    pending_test_attr = False
    for number, line in enumerate(lines, 1):
        stripped = line.strip()
        if skip_depth is None:
            if TEST_MODULE.match(line):
                pending_test_attr = True
            elif pending_test_attr and stripped.startswith(("mod ", "pub mod ", "pub(crate) mod ", "fn ", "pub fn ", "pub(crate) fn ")):
                if stripped.endswith(";"):
                    pending_test_attr = False
                else:
                    skip_depth = depth
                    pending_test_attr = False
            elif stripped and not stripped.startswith(("#", "//")):
                pending_test_attr = False
        opened = line.count("{") - line.count("}")
        if skip_depth is None and not stripped.startswith("//"):
            yield number, line
        depth += opened
        if skip_depth is not None and depth <= skip_depth and "}" in line:
            skip_depth = None


def violations():
    for base in SCAN:
        for path in sorted((ROOT / base).rglob("*.rs")):
            rel = path.relative_to(ROOT).as_posix()
            if "/agent_state/" in rel or "/tests/" in rel or path.name.endswith("tests.rs") or path.name.startswith("tests_"):
                continue
            for number, line in production_lines(path):
                for kind, pattern in PATTERNS:
                    if not pattern.search(line):
                        continue
                    if kind == "env" and '"PERRY_' in line:
                        continue
                    yield rel, number, kind, line.strip()


def main():
    allow = []
    for raw in ALLOWLIST.read_text(encoding="utf-8").splitlines():
        if not raw.strip() or raw.startswith("#"):
            continue
        path, needle, _reason = (raw.split("|", 2) + ["", ""])[:3]
        allow.append([path.strip(), needle.strip(), 0])
    bad = []
    for rel, number, kind, text in violations():
        hit = next((a for a in allow if a[0] == rel and a[1] in text), None)
        if hit:
            hit[2] += 1
            continue
        bad.append(f"{rel}:{number}: [{kind}] {text}")
    if "--list" in sys.argv:
        print("\n".join(bad))
        return 0
    stale = [f"{a[0]}|{a[1]}" for a in allow if a[2] == 0]
    for line in bad:
        print(f"agent-process-state: {line}")
    for entry in stale:
        print(f"agent-process-state: stale allowlist entry (matches nothing): {entry}")
    if bad or stale:
        print(
            f"agent-process-state: {len(bad)} violation(s), {len(stale)} stale entr(y/ies). Route the "
            "site through perry_runtime::agent_state (cwd/os_path, env::std_var..., stdio::stdout()...) "
            "or allowlist it with a reason."
        )
        return 1
    print(f"agent-process-state: ok ({sum(a[2] for a in allow)} allowlisted sites)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
