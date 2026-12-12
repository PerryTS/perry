"""Check an experimental browser bundle against the same module under Wasmtime."""
import argparse
import os
from pathlib import Path
import subprocess
import tempfile


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("compiler", type=Path)
    args = parser.parse_args()
    compiler = args.compiler.resolve()
    with tempfile.TemporaryDirectory() as work:
        root = Path(work)
        source = root / "app.ts"
        source.write_text('console.log("start");\n'
                          'Promise.resolve(1).then(x => console.log("microtask", x));\n'
                          'setTimeout(() => console.log("timer"), 10);\n')
        output = root / "dist"
        compile_page = [compiler, "compile", source, "--target", "web-runtime", "-o", output]
        subprocess.run(compile_page, cwd=root, check=True, timeout=120)
        if {f.name for f in output.iterdir()} != {"app.wasm", "index.html", "perry-host.js"}:
            raise SystemExit("Unexpected web-runtime bundle contents")
        host = output / "perry-host.js"
        host.unlink()
        subprocess.run(compile_page, cwd=root, check=True, timeout=120)
        wasmtime = os.environ.get("WASMTIME", "wasmtime")
        for command in ([wasmtime, "run", "-W", "exceptions=y", output / "app.wasm"], ["node", host]):
            run = subprocess.run(command, cwd=root, capture_output=True, timeout=30)
            if (run.returncode, run.stdout, run.stderr) != (0, b"start\nmicrotask 1\ntimer\n", b""):
                raise SystemExit(f"Unexpected result: {run}")
        page = output / "index.html"
        page.write_text("unrelated page")
        result = subprocess.run(compile_page, cwd=root, capture_output=True, timeout=120)
        if not result.returncode or b"index.html" not in result.stderr or page.read_text() != "unrelated page":
            raise SystemExit("Overwrote or failed to diagnose an unrelated page")


if __name__ == "__main__":
    main()
