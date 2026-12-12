"""Check an experimental browser bundle against the same module under Wasmtime."""
import argparse
import os
from pathlib import Path
import subprocess
import tempfile


def check_handoff(compiler, root):
    source = root / "loop.ts"
    source.write_text("""console.log("start");
Promise.resolve(1).then(x => console.log("microtask", x));
setTimeout(() => {
    console.log("timer");
    Promise.resolve(2).then(x => console.log("after timer", x));
    setImmediate(() => {
        console.log("check");
        setImmediate(() => console.log("next check"));
    });
}, 20);
""")
    output = root / "loop"
    subprocess.run([compiler, "compile", source, "--target", "web-runtime", "-o", output],
                   cwd=root, check=True, timeout=120)
    # Stand in for a UI adapter requesting control before _start returns.
    # The generated host must run the real guest callbacks, not this fixture.
    handoff = root / "handoff.cjs"
    handoff.write_text("""const { instantiate, promising } = WebAssembly;
const release = process.argv[2] === "release";
let guest, started = false, yielded = true, released = false, turns = 0;
WebAssembly.instantiate = async (...args) => {
    const instance = await instantiate(...args);
    guest = instance.exports;
    guest.js_set_event_loop_host_driven(1);
    if (!guest.js_event_loop_host_driven()) throw new Error("handoff failed");
    return instance;
};
WebAssembly.promising = fn => {
    const call = promising(fn);
    if (fn === guest._start) return async () => {
        await call();
        started = true;
    };
    if (fn !== guest.perry_web_loop_turn) return call;
    return async () => {
        if (!started || !yielded || released) throw new Error("unexpected host turn");
        turns++;
        yielded = false;
        const delay = await call();
        // Queue before the host's next wake. A microtask alone must not count as a yield.
        if (delay >= 0) setTimeout(() => {
            yielded = true;
            if (release) {
                guest.js_set_event_loop_host_driven(0);
                released = true;
            }
        }, 0);
        return delay;
    };
};
process.on("beforeExit", () => {
    if (release ? !released || turns !== 1 : turns < 2) throw new Error("missing handoff");
});
""")
    command = ["node", "--require", handoff, output / "perry-host.js"]
    run = subprocess.run(command, cwd=root, capture_output=True, timeout=30)
    expected = b"start\nmicrotask 1\ntimer\nafter timer 2\ncheck\nnext check\n"
    if (run.returncode, run.stdout, run.stderr) != (0, expected, b""):
        raise SystemExit(f"Host-driven turn failed: {run}")
    stopped = subprocess.run([*command, "release"], cwd=root, capture_output=True, timeout=30)
    if stopped.returncode or stopped.stderr or b"next check" in stopped.stdout:
        raise SystemExit(f"Turn ran after release: {stopped}")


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
        check_handoff(compiler, root)


if __name__ == "__main__":
    main()
