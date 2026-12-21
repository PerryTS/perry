#!/usr/bin/env python3
"""Gate Linux release builds. Pass base and candidate target/release directories.

Use cargo build-perry --release and generate gc_call_effects sidecars for both.
Run again with selected archives when testing a feature-selected distribution.
"""

import argparse
from collections import Counter
import os
from pathlib import Path
import re
import subprocess
import tempfile


PROGRAMS = {
    "empty": ("", ""),
    "console": ('console.log("hello");', "hello\n"),
    "path": ('import { basename } from "node:path"; console.log(basename(process.argv[2]));',
             "leaf\n"),
    "zlib": ('import { gzipSync } from "node:zlib"; console.log(gzipSync(process.argv[2]).length);',
             "29\n"),
}


def output(*args):
    return subprocess.check_output(args, text=True)


def workspace(release):
    root = release.parent.parent
    for path in (root, root / "src"):
        if (path / "rust-toolchain.toml").is_file():
            return path
    raise ValueError(f"No workspace for {release}")


def measure(release, work, source, expected):
    binary = work / "program"
    env = dict(os.environ, PERRY_RUNTIME_DIR=str(release), PERRY_KEEP_SYMBOLS="1",
               PERRY_WORKSPACE_ROOT=str(workspace(release)), PERRY_CACHE_DIR=str(work / "cache"))
    subprocess.run([release / "perry", "compile", "--no-cache", "--no-auto-optimize",
                    source, "-o", binary], cwd=work, env=env, check=True,
                   stdout=subprocess.DEVNULL)
    symbols = output("nm", "-C", "-j", binary).splitlines()
    if not symbols:
        raise RuntimeError(f"No symbols in {binary}")
    sqlite = Counter(s for s in symbols if re.search("sqlite|bs3", s, re.I))
    subprocess.run(["strip", "--strip-all", binary], check=True)
    sizes = Counter({"file": binary.stat().st_size})
    for line in output("size", "-A", "-d", binary).splitlines():
        fields = line.split()
        if len(fields) == 3 and fields[1].isdigit():
            sizes[fields[0]] += int(fields[1])
    if not sizes[".text"]:
        raise RuntimeError("Missing .text")
    if output(binary, "/tmp/leaf") != expected:
        raise RuntimeError(f"Unexpected output for {source}")
    return sizes, sqlite


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("base", type=Path)
    parser.add_argument("head", type=Path)
    args = parser.parse_args()
    releases = [p.resolve(strict=True) for p in (args.base, args.head)]
    if len({(workspace(p) / "rust-toolchain.toml").read_bytes() for p in releases}) != 1:
        parser.error("Use matching Rust toolchains")
    failed = False
    with tempfile.TemporaryDirectory() as directory:
        work = Path(directory)
        for label, (code, expected) in PROGRAMS.items():
            source = work / f"{label}.ts"
            source.write_text(code)
            (base, old), (head, new) = [measure(r, work, source, expected) for r in releases]
            print(label, "metric", "base", "head", "delta", sep="\t")
            for key in sorted(base.keys() | head.keys()):
                delta = head[key] - base[key]
                print(label, key, base[key], head[key], delta, sep="\t")
                failed |= delta > 0
            for symbol, count in (new - old).items():
                print(label, "added", count, symbol, sep="\t")
                failed = True
            print(label, "sqlite/bs3 symbols", sum(old.values()), sum(new.values()), sep="\t")
    raise SystemExit(int(failed))


if __name__ == "__main__":
    main()
