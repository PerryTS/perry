#!/usr/bin/env python3
"""Start this worktree's target/ from an APFS clone of a built one.

    scripts/dev_target_clone.py <built worktree>

Cargo compares mtimes, and a fresh checkout is newer than every artifact, so
each source file that equals the built worktree's gets that file's mtime. The
others get the current time and are rebuilt: this checkout can be older than
that build. The build scripts of workspace crates run again, and so do crates
that hold their own path: those name the other worktree.
"""
import fcntl
import os
from pathlib import Path
import shutil
import subprocess
import sys

PROFILE = "perry-dev"


def git(root, *args):
    out = subprocess.run(["git", *args, "-z"], cwd=root, check=True, capture_output=True, text=True)
    return [entry for entry in out.stdout.split("\0") if entry]


def contents(root):
    """Blob id by path, for the files that equal their index entry."""
    entries = (entry.split("\t", 1) for entry in git(root, "ls-files", "--stage"))
    blobs = {name: meta for meta, name in entries}
    for name in git(root, "diff", "--name-only"):
        blobs.pop(name, None)
    return blobs


def share_mtimes(source, root):
    """Give equal files, and directories with equal listings, the source's mtime.

    Every other file becomes newer than the cloned artifacts.
    """
    theirs = contents(source)
    same = [name for name, blob in contents(root).items() if theirs.get(name) == blob]
    folders = [folder for folder in {os.path.dirname(name) for name in same}
               if sorted(os.listdir(root / folder)) == sorted(os.listdir(source / folder))]
    for name in same + folders:
        stat = os.lstat(source / name)
        os.utime(root / name, ns=(stat.st_atime_ns, stat.st_mtime_ns), follow_symlinks=False)
    for name in set(git(root, "ls-files", "--cached", "--others", "--exclude-standard")).difference(same):
        if os.path.lexists(root / name):
            os.utime(root / name, follow_symlinks=False)
    return len(same)


def forget_located_units(source, root, build):
    """Drop what holds the other worktree's path, so Cargo makes it again here."""
    for script in root.glob("crates/*/build.rs"):
        for run in build.glob(f"{script.parent.name}/*/run"):
            shutil.rmtree(run)
    # A crate that reads env!("CARGO_MANIFEST_DIR") would read the other sources.
    located = f"# env-dep:CARGO_MANIFEST_DIR={source}/"
    for package in root.glob("crates/*"):
        for info in build.glob(f"{package.name}/*/out/*.d"):
            fingerprint = info.parent.parent / "fingerprint"
            if fingerprint.is_dir() and located in info.read_text():
                shutil.rmtree(fingerprint)


def main(source, root):
    source, root = Path(source).resolve(), Path(root).resolve()
    built, ours = source / "target" / PROFILE, root / "target" / PROFILE
    if source == root or not (built / "build").is_dir():
        sys.exit(f"dev_target_clone: {built} is not another worktree's build")
    if ours.exists():
        sys.exit(f"dev_target_clone: {ours} exists; this is for a new worktree")
    locks = [open(p) for p in built.glob(".cargo*lock")]
    try:
        for lock in locks:
            fcntl.flock(lock, fcntl.LOCK_SH | fcntl.LOCK_NB)
    except BlockingIOError:
        sys.exit(f"dev_target_clone: a cargo command is running in {source}; pick another worktree")
    ours.parent.mkdir(exist_ok=True)
    partial = ours.with_name(f"{PROFILE}.partial")
    if partial.exists():
        shutil.rmtree(partial)
    # -c clones blocks on APFS (no copy, no space); -p keeps the mtimes.
    subprocess.run(["cp", "-cRp", built, partial], check=True)
    forget_located_units(source, root, partial / "build")
    same = share_mtimes(source, root)
    partial.rename(ours)
    print(f"dev_target_clone: {ours} from {source}, {same} source files unchanged")


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    main(sys.argv[1], Path(__file__).parent.parent)
