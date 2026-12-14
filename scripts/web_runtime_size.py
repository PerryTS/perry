#!/usr/bin/env python3
"""Profile a WASM file or measure a disposable web-runtime A/B build."""
import argparse
from collections import Counter
import gzip
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess

SECTIONS = "custom type import function table memory global export start element code data datacount tag".split()
BROTLI = """
const z = require('node:zlib');
const bytes = require('node:fs').readFileSync(0);
console.log(z.brotliCompressSync(bytes, {
    params: { [z.constants.BROTLI_PARAM_QUALITY]: 6 }
}).length);
"""


def uint(data, pos):
    value = 0
    for shift in range(0, 35, 7):
        if pos >= len(data):
            break
        byte = data[pos]
        pos += 1
        value |= (byte & 127) << shift
        if byte < 128 and value < 2**32:
            return value, pos
    raise ValueError("Invalid WASM section length")


def sections(data):
    if data[:8] != b"\0asm\1\0\0\0":
        raise ValueError("Expected a core WASM v1 module")
    yield "header", data[:8]
    pos = 8
    while pos < len(data):
        start = pos
        kind = data[pos]
        size, pos = uint(data, pos + 1)
        end = pos + size
        if end > len(data) or kind >= len(SECTIONS):
            raise ValueError("Truncated or unknown WASM section")
        name = SECTIONS[kind]
        if kind == 0:
            length, pos = uint(data, pos)
            if pos + length > end:
                raise ValueError("Truncated custom section name")
            name += ":" + data[pos:pos + length].decode()
        yield name, data[start:end]
        pos = end


def digest(data):
    return hashlib.sha256(data).hexdigest()


def profile(path):
    data = path.read_bytes()
    result = {
        "sha256": digest(data),
        "raw": len(data),
        "gzip": len(gzip.compress(data, compresslevel=9, mtime=0)),
        "br": int(subprocess.check_output(["node", "-e", BROTLI], input=data)),
    }
    if path.suffix == ".wasm":
        counts = Counter()
        for name, chunk in sections(data):
            counts[name] += len(chunk)
        result["sections"] = counts
    return result


FIXTURES = {
    "comment": "// Empty\n",
    "empty": "",
    "console": 'console.log("hello");\n',
    "path": 'import { join } from "node:path";\nconsole.log(join("a", "b"));\n',
    "timer": 'Promise.resolve(1).then(() => console.log("promise"));\n'
             'setTimeout(() => console.log("timer"), 10);\n',
}
METADATA = {"custom:perry_" + suffix for suffix in (
    "atoms", "layouts", "program", "strings", "realm", "literal_layouts", "keys",
)}


def run(cwd, *command):
    p = subprocess.run(command, cwd=cwd, capture_output=True, timeout=30)
    return {"stdout": p.stdout.decode(), "stderr": p.stderr.decode(), "exit": p.returncode}


def measure(directory, oracle):
    result = {
        "host": run(directory, "node", "perry-host.js"),
        "wasmtime": run(directory, os.environ["WASMTIME"], "app.wasm"),
    }
    for engine, observed in result.items():
        if observed != oracle:
            raise ValueError(f"{directory} {engine}: got {observed}, expected {oracle}")
    assets = {p.name: profile(p) for p in sorted(directory.iterdir()) if p.is_file() and p.suffix != ".br"}
    result["assets"] = assets
    result["total"] = {key: sum(a[key] for a in assets.values()) for key in ("raw", "gzip", "br")}
    return result


def experiment(root):
    perry = Path(os.environ["PERRY_BIN"]).resolve()
    runtime = Path(os.environ["PERRY_RUNTIME_DIR"]).resolve()
    root.mkdir()
    report = {
        "perry_sha256": digest(perry.read_bytes()),
        "runtime_sha256": digest((runtime / "libperry_runtime.a").read_bytes()),
        "node": subprocess.check_output(["node", "--version"], text=True).strip(),
        "fixtures": {},
    }
    for name, source in FIXTURES.items():
        # Absolute paths affect the guest. Archive the comment build before
        # compiling the blank CommonJS marker at exactly the same path.
        work = root / ("empty" if name == "comment" else name)
        work.mkdir()
        (work / "app.ts").write_bytes(source.encode())
        oracle = run(work, "node", "app.ts")
        if oracle["exit"] or oracle["stderr"]:
            raise ValueError(f"{name} reference failed: {oracle}")
        env = dict(os.environ, PERRY_RUNTIME_DIR=str(runtime), PERRY_NO_AUTO_OPTIMIZE="1",
                   PERRY_EXTRA_LINK_ARGS="-Map=link.map", TMPDIR=str(work))
        subprocess.run([perry, "compile", "app.ts", "--target", "web-runtime",
                        "--no-cache", "-o", "baseline"], cwd=work, env=env,
                       check=True, stdout=subprocess.PIPE, timeout=120)
        baseline = work / "baseline"
        trimmed = work / "trimmed"
        shutil.copytree(baseline, trimmed)
        module = trimmed / "app.wasm"
        module.write_bytes(b"".join(chunk for key, chunk in sections(module.read_bytes())
                                    if key not in METADATA))
        report["fixtures"][name] = {
            "source_sha256": digest(source.encode()),
            "oracle": oracle,
            "baseline": measure(baseline, oracle),
            "trimmed": measure(trimmed, oracle),
        }
        if name == "comment":
            work.rename(root / name)
    return report


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group(required=True)
    mode.add_argument("--inspect", type=Path, help="profile one .wasm file")
    mode.add_argument("--out", type=Path, help="create a new scratch directory for both arms")
    args = parser.parse_args()
    result = profile(args.inspect) if args.inspect else experiment(args.out.resolve())
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
