#!/usr/bin/env python3
"""RUSTC_WRAPPER that skips a workspace crate whose inputs did not change.

Cargo rebuilds a crate when the build script of a dependency ran again, even
if it wrote the same bytes. The realm generators read every crate linked with
the runtime, so an edit in perry-ext-http recompiles perry-runtime,
perry-codegen, perry-wpfacts and perry from unchanged inputs. This wrapper
compares the content of everything rustc read last time and, when all of it is
equal, keeps the outputs and replays the messages. When it does run rustc, a
lane build gets exactly Cargo's arguments; a perry-dev build also gets the
parallel frontend, which halves the front half of perry-runtime.

The record sits in the target dir, so it lives and dies with it.

Opt in for a lane build, from the repository root:

  RUSTC_WRAPPER="$PWD/scripts/build/rustc_cutoff.py" cargo build --profile lane ...

Every other profile, and every build with `CI` set, goes straight to rustc, as
if there were no wrapper. The one exception is `perry-dev` under
PERRY_RUSTC_CUTOFF_DEV=1, which only scripts/dev_build.sh sets.

After a killed build the next one waits until a rustc that outlived the kill
has ended (minutes for perry-runtime); that wait is not a hang.
"""
import fcntl
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import time

VERSION = 2
LINKED = (".rlib", ".rmeta", ".a", ".o", ".dylib", ".so")
# What rustc and the linker read from the environment without a dep-info line.
# Cargo's package variables can reach a proc macro that way too.
UNREPORTED = re.compile(
    r"CARGO_PKG_.*|RUST.*|.*_DEPLOYMENT_TARGET|SDKROOT|PATH|LIBRARY_PATH|SOURCE_DATE_EPOCH")


def profile(out_dir):
    """The profile directory of a Cargo --out-dir, or None for an unknown layout.

    Read from the end: the target directory above it can have any name.
    """
    parts = Path(out_dir).parts
    if len(parts) >= 5 and parts[-1] == "out" and parts[-4] == "build":
        return parts[-5]  # <profile>/build/<package>/<hash>/out
    if len(parts) >= 2 and parts[-1] in ("deps", "examples"):
        return parts[-2]
    if len(parts) >= 3 and parts[-2] == "build":
        return parts[-3]  # <profile>/build/<package>-<hash>, a build script
    return None


def enabled(args, out_dir):
    if "CI" in os.environ:
        return False
    # Neither profile uses LTO, so a command with it belongs to another one.
    if any(v.startswith(("lto", "linker-plugin-lto")) for v in option(args, "-C")):
        return False
    name = profile(out_dir)
    return name == "lane" or (
        name == "perry-dev" and os.environ.get("PERRY_RUSTC_CUTOFF_DEV") == "1")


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


def rustc_identity(rustc):
    """The driver is a library beside this small binary, so ask it as well."""
    path = shutil.which(rustc)
    version = subprocess.run([rustc, "-vV"], capture_output=True, text=True, check=True).stdout
    return [path, file_hash(path), version]


def linked_files(args):
    """The crates and native libraries on the command line's search paths, and
    every other file it names: a linker script, a profile, a target."""
    files = {part for arg in args for part in re.split("[=,]", arg) if os.path.isfile(part)}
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
    inputs = {
        "version": VERSION,
        "command": [rustc_identity(rustc), os.getcwd(), args],
        "env": {**{k: v for k, v in os.environ.items() if UNREPORTED.fullmatch(k)}, **env},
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


def changed_since(started, dep_file, inputs):
    """Whether an input may differ from what rustc read."""
    sources = dep_info(dep_file)[0]
    for path in inputs["files"]:
        if inputs["files"][path] is None:
            return True
        stat = os.stat(path)
        if path in sources:
            # An editor or a copy can set an old mtime, but not an old ctime.
            if max(stat.st_mtime, stat.st_ctime) >= started:
                return True
        # Cargo starts a crate at the metadata of its dependencies, whose .rlib
        # may still be written: rustc does not read it then.
        elif not path.endswith(".rlib") and stat.st_mtime >= started:
            return True
    return False


def artifacts(messages):
    """The names of the files that rustc told Cargo it wrote."""
    names = set()
    for line in messages:
        if line.startswith("{") and "artifact" in (message := json.loads(line)):
            names.add(Path(message["artifact"]).name)
    return names


def store(record, saved, out_dir, stem, inputs, messages):
    """Make a finished compile reusable, in one step: the rename of the record.

    There is no record while rustc runs or the files are collected (main deletes
    it first), so a build that stops anywhere before leaves nothing to match.
    The record holds the hash of every output, so after a power failure a file
    that did not reach the disk does not match it.
    """
    shutil.rmtree(saved, ignore_errors=True)
    saved.mkdir(parents=True)
    for path in outputs(out_dir, stem):
        os.link(path, saved / path.name)
    hashes = {p.name: file_hash(p) for p in saved.iterdir()}
    if None in hashes.values() or not artifacts(messages) <= hashes.keys():
        return
    partial = record.with_suffix(".partial")
    with open(partial, "w") as f:
        json.dump({"inputs": inputs, "outputs": hashes, "stderr": "".join(messages)}, f)
        f.flush()
        os.fsync(f.fileno())
    os.replace(partial, record)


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
    if not (crate and out and source.startswith("crates/") and enabled(args, out[0])):
        os.execvp(rustc, [rustc, *args])
    # Cargo names a library foo-<hash> and a binary foo.
    stem = crate[0] + (suffix[0].split("=", 1)[1] if suffix else "")
    out_dir = Path(out[0])
    # Cargo empties the output directory before it runs rustc.
    dep_file, saved = out_dir / f"{stem}.d", out_dir.parent / "cutoff" / stem
    record = saved.with_name(f"{stem}.json")
    try:
        saved.parent.mkdir(parents=True, exist_ok=True)
        # rustc inherits the lock: one that outlives a killed build still writes
        # to the output directory, and the next build waits for it here.
        lock = os.open(saved.with_name(f"{stem}.lock"), os.O_CREAT | os.O_RDWR, 0o644)
        os.set_inheritable(lock, True)
        fcntl.flock(lock, fcntl.LOCK_EX)
    except OSError:
        os.execvp(rustc, [rustc, *args])
    replay = None
    try:
        old = json.loads(record.read_text())
        if reusable(old, saved, rustc, args, dep_file.name):
            restore(saved, out_dir)
            replay = old["stderr"]
    except FileNotFoundError:
        pass
    except Exception as error:  # Whatever is wrong with a record, rustc is right.
        print(f"rustc_cutoff: {stem}: record not used: {error!r}", file=sys.stderr)
    if replay is not None:
        sys.stderr.write(replay)
        return 0
    record.unlink(missing_ok=True)
    # File times come from a clock that can be a tick behind this one.
    started = time.time() - 0.01
    # The parallel frontend, which a stable rustc refuses: Cargo and
    # .cargo/config.toml pass a -Z flag of their own only to a nightly one.
    # Not for `lane`, whose binaries must be those of a build without the wrapper.
    threads = ["-Zthreads=8"] if "-Z" in args and profile(out[0]) == "perry-dev" else []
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
        try:
            inputs = snapshot(rustc, args, dep_file)
            if not changed_since(started, dep_file, inputs):
                store(record, saved, out_dir, stem, inputs, messages)
        except Exception as error:  # The compile itself is good; a full disk is not its failure.
            print(f"rustc_cutoff: {stem}: result not kept: {error!r}", file=sys.stderr)
    return status


if __name__ == "__main__":
    sys.exit(main(sys.argv[1], sys.argv[2:]))
