"""Where a baseline is at a merge base, which can be older than `scripts/check/baselines/`.

Delete this module, and use the path itself, once no open branch starts before that folder.
"""
import subprocess


def path_at(ref, path, root):
    """`path`, or its place in the top of `scripts/` when only that one exists at `ref`."""
    old = path.replace("scripts/check/baselines/", "scripts/")

    def exists(candidate):
        return subprocess.run(["git", "cat-file", "-e", f"{ref}:{candidate}"], cwd=root,
                              capture_output=True, check=False).returncode == 0

    return old if exists(old) and not exists(path) else path
