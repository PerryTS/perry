#!/usr/bin/env python3
"""Delete the variants in target/perry-dev that the newest builds did not use.

    scripts/build/dev_prune.py          # before a build: keeps what the last three used
    scripts/build/dev_prune.py clean    # after a build: keeps what that one used,
                                        # without the incremental cache

A crate built with other features, dependencies or flags is another unit, and Cargo never
deletes the old one. It does touch the fingerprint of every unit that a build uses
(`mtime-on-use` in .cargo/config.toml), so that time is the last use of a unit.

Only scripts/dev_build.sh starts this. It works on the target/ of its own checkout, and does
nothing while a Cargo command holds that directory.
"""
from collections import Counter, defaultdict
import contextlib
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import time

KEPT_BUILDS = 3
# A program that a command left running, or the other side of a comparison, is younger.
KEPT_SECONDS = 3600
UNIT_NAME = re.compile(r"(?:test-)?(?:lib|bin|example|bench|integration-test|build-script)-(.+)")


def lock(path):
    """The lock that Cargo holds during a build, or OSError when it does."""
    file = open(path, "a+b")
    try:
        if os.name == "nt":
            import msvcrt
            file.seek(0)
            msvcrt.locking(file.fileno(), msvcrt.LK_NBLCK, 1)
        else:
            import fcntl
            fcntl.flock(file, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except OSError:
        file.close()
        raise
    return file


def real_dirs(path):
    """The directories in `path`; a link or a junction could lead out of target/."""
    with contextlib.suppress(FileNotFoundError), os.scandir(path) as entries:
        for entry in entries:
            # A junction counts as a directory; `is_junction` needs Python 3.12.
            attributes = getattr(entry.stat(follow_symlinks=False), "st_file_attributes", 0)
            if entry.is_dir(follow_symlinks=False) and not attributes & 0x400:
                yield Path(entry.path)


def units(out):
    """Each unit with its last use and its crate names."""
    for package in real_dirs(out / "build"):
        for unit in real_dirs(package):
            used, crates = 0, set()
            with contextlib.suppress(FileNotFoundError), os.scandir(unit / "fingerprint") as entries:
                for entry in entries:
                    used = max(used, entry.stat().st_mtime)
                    if (name := UNIT_NAME.fullmatch(entry.name)) and not name[1].endswith(".json"):
                        crates.add(name[1].replace("-", "_"))
            yield unit, used, crates


def newest_builds(starts, uses):
    """The starts that still count: a build whose units a later one all used again does not."""
    ends = [*starts[1:], float("inf")]
    return [start for start, end in zip(starts, ends)
            if any(start <= used < end for used in uses)][-KEPT_BUILDS:]


def old_variants(out, oldest):
    """The units last used before `oldest`, and the incremental caches without a unit."""
    old, kept = [], Counter()
    found = list(units(out))
    # scripts/dev_build.sh reads the newest one.
    manifests = list((out / "build/perry-runtime").glob("*/out/realm-v1.json"))
    manifest = max(manifests, key=lambda path: path.stat().st_mtime, default=None)
    for unit, used, crates in found:
        if used < oldest and (manifest is None or unit not in manifest.parents):
            old.append(unit)
        else:
            kept.update(crates)
    caches = defaultdict(list)
    for cache in real_dirs(out / "incremental"):
        caches[cache.name.rpartition("-")[0]].append((cache.stat().st_mtime, cache))
    # Its name does not tell the unit, but each unit has one. A wrong guess costs a slower
    # compile of one crate, never a wrong result.
    for crate, dirs in caches.items():
        for used, cache in sorted(dirs, reverse=True)[kept[crate]:]:
            if used < oldest:
                old.append(cache)
    return old


def refuse_when_used(root):
    """Exit when a process has a file open in what `clean` deletes, such as a test that runs.

    Such files can be younger than the last build, and target-instr has locks of its own.
    """
    if os.name == "nt":
        return  # There the rename fails.
    if not shutil.which("lsof"):
        sys.exit("dev_prune: `clean` needs lsof; nothing deleted")
    for name in ("target", "target-instr"):
        if (root / name).is_dir():
            # It exits with 1 both when nothing is open and when it failed.
            found = subprocess.run(["lsof", "-w", "-t", "+D", name], cwd=root, capture_output=True, text=True)
            if found.stdout:
                sys.exit(f"dev_prune: a process has files open in {name} (lsof +D {name}); nothing deleted")
            if found.stderr:
                sys.exit(f"dev_prune: lsof failed; nothing deleted\n{found.stderr}")


def prune(root, clean=False, now=None):
    """Move the old variants to the trash directory. Returns it with their number."""
    now = now or time.time()
    target, out = root / "target", root / "target/perry-dev"
    if not (out / "build").is_dir():
        out.mkdir(parents=True, exist_ok=True)
    trash = target / ".dev-trash"
    # `real_dirs` sees the links inside these, not that one of them is a link itself.
    for path in (out, out / "build", out / "incremental", trash):
        if path.resolve() != root.resolve() / path.relative_to(root):
            message = f"dev_prune: {path} is a link; nothing deleted"
            if clean:
                sys.exit(message)
            print(message, file=sys.stderr)
            return None, 0
    log = out / ".dev-builds"
    with contextlib.ExitStack() as held:
        try:
            for name in (".cargo-lock", ".cargo-build-lock", ".cargo-artifact-lock"):
                held.enter_context(lock(out / name))
        except OSError:
            message = "dev_prune: another build uses target/perry-dev; nothing deleted"
            if clean:
                sys.exit(message)
            print(message, file=sys.stderr)
            return None, 0
        starts = [float(line) for line in log.read_text().split()] if log.exists() else []
        if clean:
            if not starts:
                sys.exit("dev_prune: no build is recorded; nothing deleted")
            oldest = starts[-1]
        else:
            starts = newest_builds(starts, [used for _, used, _ in units(out)])
            # Before that there is no telling what a build used.
            oldest = min(starts[0], now - KEPT_SECONDS) if len(starts) == KEPT_BUILDS else 0
            log.write_text("".join(f"{start}\n" for start in [*starts, now]))
        old = old_variants(out, oldest)
        if clean:
            old += [path for path in real_dirs(root) if path.name == "target-instr"]
            old = [path for path in old if path.parent.name != "incremental"]
            old += [path for path in real_dirs(out) if path.name == "incremental"]
        if not old and not trash.exists():
            return None, 0
        trash.mkdir(exist_ok=True)
        # Renamed first: a Cargo command that starts meanwhile sees whole units only.
        moved, box = 0, Path(tempfile.mkdtemp(dir=trash))
        for path in old:
            # Windows refuses when a process has a file of it open.
            with contextlib.suppress(OSError):
                path.rename(box / str(moved))
                moved += 1
        return trash, moved


def main(root, args):
    if args not in ([], ["clean"]):
        sys.exit(__doc__)
    if args:
        refuse_when_used(root)
    trash, moved = prune(root, clean=bool(args))
    if trash is None:
        return
    print(f"dev_prune: {moved} old directories leave target/perry-dev", file=sys.stderr)
    if args:
        shutil.rmtree(trash, ignore_errors=True)
        return
    # Deleting takes longer than a build with nothing to do.
    detached = ({"creationflags": subprocess.CREATE_NO_WINDOW | subprocess.CREATE_NEW_PROCESS_GROUP}
                if os.name == "nt" else {"start_new_session": True})
    subprocess.Popen([sys.executable, "-c", "import shutil, sys; shutil.rmtree(sys.argv[1], ignore_errors=True)",
                      str(trash)], stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                     stderr=subprocess.DEVNULL, cwd=root, **detached)


if __name__ == "__main__":
    main(Path(__file__).resolve().parents[2], sys.argv[1:])
