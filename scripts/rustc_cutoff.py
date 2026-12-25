#!/usr/bin/env python3
"""RUSTC_WRAPPER that skips a workspace crate whose inputs did not change.

Cargo rebuilds a crate when the build script of a dependency ran again, even
if it wrote the same bytes. The realm generators read every crate linked with
the runtime, so an edit in perry-ext-http recompiles perry-runtime,
perry-codegen, perry-wpfacts and perry from unchanged inputs. This wrapper
compares the content of everything rustc read last time and, when all of it is
equal, keeps the outputs and replays the messages. When it does run rustc, it
turns on the parallel frontend, which halves the front half of perry-runtime.

The record sits in the target dir, so it lives and dies with it.
Only scripts/dev_build.sh sets this wrapper; release builds never do.
"""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time

VERSION = 1
LINKED = (".rlib", ".rmeta", ".a", ".o", ".dylib", ".so")


def file_hash(path):
    try:
        with open(path, "rb") as f:
            return hashlib.file_digest(f, "sha256").hexdigest()
    except OSError:
        return None


def option(args, name):
    """Every value of `name value` and `name=value`."""
    values = [b for a, b in zip(args, args[1:]) if a == name]
    return values + [a[len(name) + 1:] for a in args if a.startswith(name + "=")]


def dep_info(path):
    """The files and the environment that rustc's dep-info names."""
    files, env = set(), {}
    for line in path.read_text().splitlines():
        if line.startswith("# env-dep:"):
            name = line[len("# env-dep:"):].split("=", 1)[0]
            env[name] = os.environ.get(name)
        elif line.endswith(":") and not line.startswith("#"):
            files.add(line[:-1].replace("\\ ", " "))
    return files, env


def linked_files(args):
    """The crates and native libraries on the command line's search paths."""
    files = set()
    for value in option(args, "--extern"):
        if "=" in value:
            files.add(value.split("=", 1)[1])
    for value in option(args, "-L"):
        directory = value.rpartition("=")[2]
        for entry in os.scandir(directory) if os.path.isdir(directory) else ():
            if entry.is_file() and entry.name.endswith(LINKED):
                files.add(entry.path)
    return files


def snapshot(rustc, args, dep_file, previous=None):
    """With a prior snapshot, stop as soon as one difference proves a miss."""
    files, env = dep_info(dep_file)
    stat = os.stat(rustc)
    inputs = {
        "version": VERSION,
        "command": [rustc, stat.st_size, stat.st_mtime_ns, os.getcwd(), args],
        # Cargo's variables can reach a proc macro without a dep-info line.
        "env": {**{k: v for k, v in os.environ.items() if k.startswith("CARGO_PKG_")}, **env},
    }
    if previous is not None and any(previous.get(k) != v for k, v in inputs.items()):
        return None
    linked = linked_files(args) - files
    if previous is not None and previous.get("files", {}).keys() != files | linked:
        return None
    # A source edit invalidates the build without reading the linked archives.
    inputs["files"] = {}
    for path in sorted(files) + sorted(linked):
        digest = file_hash(path)
        if previous is not None and (digest is None or digest != previous["files"][path]):
            return None
        inputs["files"][path] = digest
    return inputs


def reusable(old, saved, rustc, args, dep_name):
    outputs = old.get("outputs", {})
    if not saved.is_dir() or dep_name not in outputs or not old.get("inputs"):
        return False
    if outputs.keys() != {p.name for p in saved.iterdir()}:
        return False
    # Validate dep-info before trusting its input list. Large outputs come last.
    dep = saved / dep_name
    if not outputs[dep_name] or file_hash(dep) != outputs[dep_name]:
        return False
    if snapshot(rustc, args, dep, old["inputs"]) != old["inputs"]:
        return False
    return all(digest and file_hash(saved / name) == digest
               for name, digest in outputs.items() if name != dep_name)


def outputs(out_dir, stem):
    """What rustc wrote: libfoo-1.rlib, foo-1.d, foo-1.<unit>.rcgu.o, foo-1."""
    return [p for p in out_dir.iterdir()
            if p.is_file() and p.name.removeprefix("lib").split(".")[0] == stem]


def keep(saved, out_dir, stem):
    shutil.rmtree(saved, ignore_errors=True)
    saved.mkdir(parents=True)
    for path in outputs(out_dir, stem):
        os.link(path, saved / path.name)
    return {p.name: file_hash(p) for p in saved.iterdir()}


def restore(saved, out_dir):
    """Put the outputs back, newer than their inputs, as Cargo requires."""
    for path in saved.iterdir():
        target = out_dir / path.name
        if not (target.exists() and target.samefile(path)):
            target.unlink(missing_ok=True)
            os.link(path, target)
        os.utime(target)


def main(rustc, args):
    crate, out = option(args, "--crate-name"), option(args, "--out-dir")
    suffix = [v for v in option(args, "-C") if v.startswith("extra-filename=")]
    source = next((a for a in args if a.endswith(".rs")), "/")
    # Third-party crates come from the registry: Cargo never reruns those.
    if not (crate and out and source.startswith("crates/")):
        os.execvp(rustc, [rustc, *args])
    # Cargo names a library foo-<hash> and a binary foo.
    stem = crate[0] + (suffix[0].split("=", 1)[1] if suffix else "")
    out_dir = Path(out[0])
    # Cargo empties the output directory before it runs rustc.
    dep_file, saved = out_dir / f"{stem}.d", out_dir.parent / "cutoff" / stem
    record = saved.with_name(f"{stem}.json")
    if record.is_file():
        try:
            old = json.loads(record.read_text())
        except ValueError:
            old = {}
        if reusable(old, saved, rustc, args, dep_file.name):
            restore(saved, out_dir)
            sys.stderr.write(old["stderr"])
            return 0
    record.unlink(missing_ok=True)
    started = time.time()
    # The parallel frontend, which a stable rustc refuses: Cargo and
    # .cargo/config.toml pass a -Z flag of their own only to a nightly one.
    threads = ["-Zthreads=8"] if "-Z" in args else []
    # The jobserver that limits the threads is an inherited descriptor.
    run = subprocess.Popen(
        [rustc, *args, *threads], stderr=subprocess.PIPE, text=True, close_fds=False)
    messages = []
    # Line by line: Cargo starts dependents at the metadata message.
    for line in run.stderr:
        messages.append(line)
        sys.stderr.write(line)
        sys.stderr.flush()
    status = run.wait()
    if status == 0 and dep_file.is_file():
        inputs = snapshot(rustc, args, dep_file)
        # A file saved while rustc ran may not be the one it read.
        if any(not os.path.exists(f) or os.stat(f).st_mtime >= started
               for f in dep_info(dep_file)[0]):
            return 0
        record.write_text(json.dumps({
            "inputs": inputs,
            "outputs": keep(saved, out_dir, stem),
            "stderr": "".join(messages),
        }))
    return status


if __name__ == "__main__":
    sys.exit(main(sys.argv[1], sys.argv[2:]))
