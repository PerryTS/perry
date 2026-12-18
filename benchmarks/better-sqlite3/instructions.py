#!/usr/bin/env python3
"""Measure Linux perf instructions per trip. Point PERRY_RUNTIME_DIR at a release build."""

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
    samples = [(trips(binary, 11000) - trips(binary, 1000)) / 10000 for _ in range(3)]
    print(mode, method, round(statistics.median(samples)), *map(round, samples),
          sep="\t", flush=True)


def main():
    print("mode\toperation\tmedian\tsample1\tsample2\tsample3")
    with tempfile.TemporaryDirectory() as work:
        for mode in ("typed", "erased", "shaped"):
            methods = {
                "repeated": 'db.prepare("select 1 as n")',
                "unique": 'db.prepare("select 1 as n -- "+i)',
                "get": "st.get()",
                "run": "st.run()",
                "setter": "st.setReadBigInts(true)" if mode == "shaped" else "st.safeIntegers(true)",
            }
            for method, call in methods.items():
                measure(Path(work), mode, method, call)


if __name__ == "__main__":
    main()
