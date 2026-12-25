"""Fresh worktree fragments for each action. No history, credentials or model code."""
import json
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]


def client(action, root):
    """Model the observed Claude preconditions and patch conflict, not a live client."""
    if delay := re.fullmatch(r"Bash sleep (\d+); (.+)", action):
        return 1, f"Blocked: sleep {delay[1]} followed by: {delay[2]}"
    if action.startswith("Monitor "):
        args = json.loads(action.removeprefix("Monitor "))
        for field in ("description", "command"):
            if not args.get(field):
                return 1, f"The required parameter `{field}` is missing"
        # Deliver the simulated completion event before running the observer.
        (root / "build.rc").write_text("7\n")
        return shell(args["command"], root)
    config = root / "config"
    original = config.read_text()
    prefix, _, operation = action.rpartition("; ")
    if edit := re.fullmatch(r"Edit\(config, (.+), (.+)\)", operation):
        if prefix != "Read(config)":
            return 1, "File has not been read yet"
        old, new = edit.groups()
    elif patch := re.fullmatch(r"Patch\((.+) -> (.+)\)", operation):
        old, new = (part.replace(" + ", "\n") for part in patch.groups())
    elif write := re.fullmatch(r"Write\(config, (.+)\)", operation):
        old, new = original, write[1].replace(" + ", "\n")
    else:
        raise ValueError(f"unknown client action: {action}")
    if original.count(old) != 1:
        return 1, "Failed to find expected lines"
    config.write_text(original.replace(old, new))
    return 0, config.read_text()


def shell(action, root):
    env = dict(PATH=str(root / "bin"), HOME=str(root), LC_ALL="C", GIT_CONFIG_NOSYSTEM="1",
               npm_config_offline="true", npm_config_ignore_scripts="true")
    setup = """run_test() { return 7; }
ps() { print -u2 'operation not permitted: ps'; return 1; }
python3() { command python3 -S "$@"; }
"""
    proc = subprocess.run(["zsh", "-fc", setup + action], cwd=root, env=env,
                          text=True, capture_output=True, timeout=10)
    return proc.returncode, (proc.stderr + proc.stdout).strip()


def replay(name, action):
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        (root / "bin").mkdir()
        for exe in ("zsh", "rg", "sed", "cat", "tail", "git", "python3", "node", "npm"):
            path = sys.executable if exe == "python3" else shutil.which(exe)
            if not path:
                raise RuntimeError(f"replay requires {exe}")
            (root / "bin" / exe).symlink_to(path)
        src = root / "crates/perry/src"
        (src / "cli").mkdir(parents=True)
        (src / "commands/compile").mkdir(parents=True)
        (src / "commands/compile.rs").write_text("mod bootstrap;\n")
        (src / "cli/mod.rs").write_text("pub struct Cli;\n")
        (src / "lib.rs").write_text("pub fn pack() {}\n// pack\n")
        (root / "probe").write_text("#!/bin/sh\necho ready\n")
        (root / "probe").chmod(0o700)
        (root / "events").write_text('{\n "verdict":"clean"\n}\n{\n "verdict":"changes"\n}\n')
        (root / "config").write_text("label=peer\nretries=1")
        (root / "build.log").write_text("started\ncomplete\n")
        if name == "process":
            (root / "build.rc").write_text("7\n")
        if name == "base" and shell("git init -q", root)[0]:
            raise RuntimeError("could not initialize fixture repository")
        if name == "oracle":
            (root / "scripts").mkdir()
            for script in ("parity.py", "parity_normalize.py"):
                shutil.copy(ROOT / "scripts" / script, root / "scripts")
            (root / "package.json").write_text('{"dependencies":{"missing-fixture":"1.0.0"}}')
            (root / ".node-version").write_text(shell("node --version", root)[1].lstrip("v"))
            cases = root / "tests/parity/language/array"
            cases.mkdir(parents=True)
            (cases / "case.ts").write_text("console.log(1)")
        if name in ("wait", "monitor", "edit", "patch"):
            return client(action, root)
        return shell(action, root)
