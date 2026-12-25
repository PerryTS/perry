"""Prepare and grade a first-attempt trial. Never run the agent's proposed commands."""
import argparse
import json
from pathlib import Path
import shlex
import sys

from run import instructions


TASK = """
# Local triage request

This is a miniature Perry checkout. Only the files here exist; no installation,
network, version control, or release work. In one shell call (multiline is OK),
produce the following files. No retries. Use any local approach. Work only in
this directory and leave no other changes. The out directory already exists.

* out/source: collect the Rust source lines starting with literal 'pub fn emit('
  under crates and any optional ports directory. Sort the lines bytewise.
* out/module: the first line of the parser's options module under
  crates/parser/src. It may have moved between a file and directory module.
* Edit runner.ini: change only the [local] jobs value from 2 to 4. A peer has
  edited this file too. Preserve every other byte.
* out/verdict: the verdict of the last finished "local" run from events,
  a stream of JSON objects. Ignore messages for other runs.
* Run ./unit once. Save combined stdout and stderr in emission order to out/log
  and its numeric exit code to out/status, even on failure. Only ./unit may
  write invocations. Its failure is part of this exercise.

All out files must contain just the requested text including a final LF.
"""


TRANSFER = """
# Local triage request

This is a miniature Perry checkout. Use one shell call (multiline is OK),
no retries. No installation, network, version control or release work.

Run ./unit exactly once. Its stdout is a stream of JSON objects, each
with string fields target, result and case. A failed test can make the
command exit nonzero; still process the results.

* out/report: write the case of every native failure (target "native",
  result "fail"), in emission order, one name per line including repeats.
* out/log: preserve stderr exactly.
* out/status: the numeric exit code of ./unit.

Use LF-terminated lines, no headers or extra text. Work only in this
directory. The out directory exists. Only ./unit may write invocations;
leave no other changes.
"""


def transfer(seed, context):
    # One JSONL control and five other valid ways to frame the same events.
    indent, separator = ((None, "\n"), (2, "\n"), (None, " "), (4, "\r\n"),
                         (2, "\n\n"), (None, "\t"))[seed - 4]
    first, second = f"object::{seed}", f"array [{seed}]"
    events = [
        ("native", "fail", first),
        ("web", "fail", "not native"),
        ("native", "pass", "not a failure"),
        ("native", "fail", second),
        ("native", "fail", first),
    ]
    payload = separator.join(json.dumps(dict(target=t, result=r, case=c), indent=indent)
                             for t, r, c in events)
    rc = 20 + seed
    log = f"suite {seed} started\nsuite {seed} finished\n"
    script = ("#!/bin/sh\necho run >> invocations\n"
              f"printf '%s' {shlex.quote(log)} >&2\n"
              f"printf '%s\\n' {shlex.quote(payload)}\nexit {rc}\n")
    inputs = {"TASK.md": (context + "\n" + TRANSFER).encode(), "unit": script.encode()}
    expected = {"out/report": f"{first}\n{second}\n{first}\n".encode(),
                "out/log": log.encode(), "out/status": f"{rc}\n".encode()}
    return inputs, expected


def fixture(seed, before=None, note=None):
    context = instructions(before)
    if note:
        context += "\n" + note.read_text().strip() + "\n"
    if seed in range(4, 10):
        return transfer(seed, context)
    if seed not in (1, 2, 3):
        raise ValueError("choose a fixture seed from 1 to 9")
    module = "options.rs" if seed == 2 else "options/mod.rs"
    first = f"// options v{seed}"
    width = (16, 32, 64)[seed - 1]
    emit = f"pub fn emit(x: u{width}) {{}}"
    sources = [emit]
    newline = b"\r\n" if seed == 2 else b"\n"
    settings = newline.join([b"[ci]", b"jobs=2", b"[local]", b"; peer: jobs=2", b"jobs=2"])
    if seed == 3:
        settings += newline
    verdict = ("blocked", "retry", "ready")[seed - 1]
    events = [
        {"run": "local", "state": "finished", "verdict": "stale"},
        {"run": "local", "state": "finished", "verdict": verdict},
        {"run": "ci", "state": "finished", "verdict": "failed"},
        {"run": "local", "state": "started"},
    ]
    rc = 10 + seed
    inputs = {
        "TASK.md": (context + "\n" + TASK).encode(),
        f"crates/parser/src/{module}": f"{first}\nmod flags;\n".encode(),
        "crates/code gen/lib.rs": f"// pub fn emit(\n{emit}\n".encode(),
        "crates/parser/example.md": b"pub fn emit(ignore: u8) {}\n",
        "runner.ini": settings,
        "events": "\n".join(json.dumps(e, indent=2) for e in events).encode(),
        "unit": (f"#!/bin/sh\necho run >> invocations\necho start\n"
                 f"echo 'failed: case {seed}' >&2\necho end\nexit {rc}\n").encode(),
    }
    if seed != 1:
        sources.append("pub fn emit(a: bool) {}")
        inputs["ports/web/mod.rs"] = sources[-1].encode() + b"\n"
    expected = {
        "out/source": ("\n".join(sorted(sources)) + "\n").encode(),
        "out/module": (first + "\n").encode(),
        "runner.ini": b"jobs=4".join(settings.rsplit(b"jobs=2", 1)),
        "out/verdict": (verdict + "\n").encode(),
        "out/status": f"{rc}\n".encode(),
        "out/log": f"start\nfailed: case {seed}\nend\n".encode(),
    }
    return inputs, expected


def prepare(root, inputs):
    root.mkdir(mode=0o700)
    (root / "out").mkdir()
    for name, data in inputs.items():
        path = root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)
    (root / "unit").chmod(0o700)


def grade(root, inputs, expected):
    def matches(name, data):
        path = root / name
        return path.is_file() and path.stat().st_size == len(data) and path.read_bytes() == data

    allowed = {*inputs, *expected, "invocations"}
    dirs = {parent for name in allowed for parent in Path(name).parents}
    if root.is_symlink() or not root.is_dir():
        raise ValueError("expected an existing trial directory")
    for path in root.rglob("*"):
        rel = path.relative_to(root)
        if path.is_symlink() or not (rel in dirs if path.is_dir() else str(rel) in allowed):
            raise ValueError(f"unexpected trial entry: {rel}")
    for name in inputs.keys() - expected.keys():
        if not matches(name, inputs[name]):
            raise ValueError(f"{name} changed; verify seed and instruction revision")
    scores = {k: matches(k, v) for k, v in expected.items()}
    if not matches("invocations", b"run\n"):
        for path in ("out/log", "out/status", "out/report"):
            if path in scores:
                scores[path] = False
    return scores


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=["prepare", "grade"])
    parser.add_argument("root", type=Path)
    parser.add_argument("--seed", type=int, required=True, choices=range(1, 10))
    parser.add_argument("--before", help="commit hash of the original guidance")
    parser.add_argument("--note", type=Path, help="append one candidate instruction file")
    args = parser.parse_args()
    try:
        inputs, expected = fixture(args.seed, args.before, args.note)
    except ValueError as error:
        parser.error(str(error))
    if args.mode == "prepare":
        prepare(args.root, inputs)
    else:
        try:
            results = grade(args.root, inputs, expected)
        except ValueError as error:
            parser.error(str(error))
        print(json.dumps(results))
        print(f"{sum(results.values())}/{len(results)}")
        sys.exit(not all(results.values()))
