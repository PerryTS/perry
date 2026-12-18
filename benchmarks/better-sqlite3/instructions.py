#!/usr/bin/env python3
"""Measure Linux perf instructions per trip. Point PERRY_RUNTIME_DIR at a release build."""

import argparse
import os
from pathlib import Path
import statistics
import subprocess
import tempfile


def trips(binary, count):
    run = subprocess.run(
        ["perf", "stat", "-x,", "-e", "instructions:u", binary, str(count)],
        capture_output=True, check=True, text=True, timeout=30,
    )
    if run.stdout.strip() != str(count):
        raise RuntimeError(f"{binary} did not complete {count} trips: {run.stdout}")
    return int(next(line.split(",")[0] for line in run.stderr.splitlines()
                    if ",instructions:u," in line))


def measure(directory, mode, method, call):
    source = directory / f"{mode}-{method}.ts"
    binary = source.with_suffix("")
    module = ('{DatabaseSync as D} from "node:sqlite"' if mode == "shaped"
              else 'D from "better-sqlite3"')
    receiver = "h." if mode == "erased" else ""
    source.write_text(f'''import {module};
const db = new D(":memory:");
const st = db.prepare("select 1 as n");
const h:any = {{db,st}};
const n=Number(process.argv[2]);
for(let i=0;i<n;++i){{{receiver}{call};}}
console.log(n);
db.close();
''')
    perry = Path(os.environ["PERRY_RUNTIME_DIR"]) / "perry"
    subprocess.run(
        [perry, "compile", "--no-auto-optimize", "--no-cache", source, "-o", binary],
        check=True, env=dict(os.environ, PERRY_KEEP_SYMBOLS="1"), stdout=subprocess.DEVNULL,
    )
    report(binary, mode, method)


def report(binary, mode, method):
    samples = [(trips(binary, 11000) - trips(binary, 1000)) / 10000 for _ in range(3)]
    print(mode, method, round(statistics.median(samples)), *map(round, samples),
          sep="\t", flush=True)


def owner_program(directory, objects, mode, method):
    """Use a test-only entry module with the usual Perry linker and runtime."""
    rt = Path(os.environ["PERRY_RUNTIME_DIR"]).resolve()
    binary = directory / f"{mode}-{method}"
    pad = binary.with_suffix(".o")
    # Match the entry's single ESM module and ask the normal linker for
    # stdlib and its runtime. Only the test object's main is entered.
    stub = directory / "link.mts"
    stub.write_text('import {DatabaseSync} from "node:sqlite"; console.log(DatabaseSync);\n')
    obj = objects / f"{mode}-{method}.o"
    subprocess.run(["objcopy", "--redefine-sym", "main=__wrap_main",
                    "--redefine-sym", "main$info=__wrap_main$info", obj, pad], check=True)
    env = dict(os.environ, PERRY_LINK_PAD=str(pad), PERRY_KEEP_SYMBOLS="1",
               PERRY_EXTRA_LINK_ARGS="-Wl,--wrap=main")
    subprocess.run([rt / "perry", "compile", "--no-auto-optimize", "--no-cache",
                    stub, "-o", binary], check=True, env=env, stdout=subprocess.DEVNULL)
    return binary


def node_program(directory, method, call):
    module = Path(__file__).resolve().parents[2] / "node_modules/better-sqlite3"
    binary = directory / f"node-{method}"
    binary.with_suffix(".cjs").write_text(f'''const D = require("{module}");
const db = new D(":memory:");
const st = db.prepare("select 1 as n");
const n=Number(process.argv[2]);
for(let i=0;i<n;++i){{{call};}}
console.log(n);
db.close();
''')
    binary.write_text('#!/bin/sh\nexec node "$0.cjs" "$@"\n')
    binary.chmod(0o755)
    return binary


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--owner-objects", type=Path,
                        help="directory of ordinary-<operation>.o owner benchmark entries")
    parser.add_argument("--node", action="store_true", help="include Node with the pinned addon")
    args = parser.parse_args()
    modes = ["typed", "erased", "shaped"]
    if args.node:
        modes.append("node")
    if args.owner_objects:
        modes.append("ordinary")
    print("mode\toperation\tmedian\tsample1\tsample2\tsample3")
    with tempfile.TemporaryDirectory() as work:
        for mode in modes:
            methods = {
                "repeated": 'db.prepare("select 1 as n")',
                "unique": 'db.prepare("select 1 as n -- "+i)',
                "get": "st.get()",
                "run": "st.run()",
                "setter": "st.setReadBigInts(true)" if mode == "shaped" else "st.safeIntegers(true)",
            }
            for method, call in methods.items():
                if mode == "node":
                    binary = node_program(Path(work), method, call)
                elif mode == "ordinary":
                    binary = owner_program(Path(work), args.owner_objects, mode, method)
                else:
                    measure(Path(work), mode, method, call)
                    continue
                report(binary, mode, method)


if __name__ == "__main__":
    main()
