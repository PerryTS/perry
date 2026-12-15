// The generated bundle of a console program, under the browser, Node and Wasmtime.
// Needs `wasmtime` on PATH, or WASMTIME.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, readdirSync, readFileSync, unlinkSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { describe, test } from "node:test";
import { brotliDecompressSync } from "node:zlib";
import { compile, compiler, eachEngine, program, until, workspace } from "./harness.mjs";

const run = (command, args) => {
    const result = spawnSync(command, args, { encoding: "utf8", timeout: 30000 });
    assert.equal(result.error, undefined);
    return { status: result.status, stdout: result.stdout, stderr: result.stderr };
};

describe("console bundle", () => {
    const root = workspace();
    const ok = { status: 0, stdout: "start\nmicrotask 1\ntimer\n", stderr: "" };

    test("holds three files, survives a recompile and runs under Node and Wasmtime", () => {
        const dir = compile(root, program("console.ts"));
        assert.deepEqual(readdirSync(dir).sort(), ["console.wasm", "index.html", "perry-host.js"]);
        unlinkSync(join(dir, "perry-host.js"));
        compile(root, program("console.ts"));
        const wasmtime = process.env.WASMTIME || "wasmtime";
        assert.deepEqual(run(wasmtime, ["run", "-W", "exceptions=y", join(dir, "console.wasm")]), ok);
        assert.deepEqual(run(process.execPath, [join(dir, "perry-host.js")]), ok);
    });

    test("refuses to overwrite an unrelated index.html", () => {
        const page = join(compile(root, program("console.ts"), { out: "unrelated" }), "index.html");
        writeFileSync(page, "unrelated page");
        assert.throws(() => compile(root, program("console.ts"), { out: "unrelated" }), /index\.html/);
        assert.equal(readFileSync(page, "utf8"), "unrelated page");
    });

    test("a host-driven event loop takes over, and stops on release", () => {
        const host = join(compile(root, program("turns.ts")), "perry-host.js");
        const args = ["--require", program("handoff.cjs"), host];
        assert.deepEqual(run(process.execPath, args), {
            status: 0, stdout: "start\nmicrotask 1\ntimer\nafter timer 2\ncheck\nnext check\n", stderr: "",
        });
        const released = run(process.execPath, [...args, "release"]);
        assert.deepEqual([released.status, released.stderr], [0, ""]);
        assert.ok(!released.stdout.includes("next check"), released.stdout);
    });
});

describe("brotli copies of the bundle", () => {
    const root = workspace();
    const bundle = ["console.wasm", "index.html", "perry-host.js"];

    test("are written only with --brotli, decompress to the originals and never outlive a build without it", () => {
        const dir = compile(root, program("console.ts"));
        assert.deepEqual(readdirSync(dir).sort(), bundle);

        compile(root, program("console.ts"), { args: ["--no-cache", "--brotli"] });
        assert.deepEqual(readdirSync(dir).sort(), bundle.flatMap(name => [name, name + ".br"]));
        for (const name of bundle)
            assert.deepEqual(brotliDecompressSync(readFileSync(join(dir, name + ".br"))),
                readFileSync(join(dir, name)), name);

        compile(root, program("console.ts"));
        assert.deepEqual(readdirSync(dir).sort(), bundle);
    });

    test("--brotli is an error for any other target", () => {
        copyFileSync(program("console.ts"), join(root, "other.ts"));
        const result = spawnSync(compiler, ["compile", "other.ts", "--target", "web", "--brotli", "-o", "other"],
            { cwd: root, encoding: "utf8", timeout: 30000 });
        assert.notEqual(result.status, 0);
        assert.match(result.stderr, /--brotli only applies to --target web-runtime/);
        assert.deepEqual(readdirSync(root).filter(name => name.startsWith("other")), ["other.ts"]);
    });
});

describe("console bundle in a browser", () => {
    const dir = compile(workspace(), program("loop.ts"));
    eachEngine(({ open }) => {
        test("renders timer output and the exit status, fetching only the bundle", async t => {
            const { page, requested } = await open(t, dir);
            const exit = await page.locator("html[data-exit-code]").getAttribute("data-exit-code", { timeout: 30000 });
            await until(page.printed, "start\ntimer\n");
            assert.equal(exit, "7");
            assert.deepEqual(requested.filter(name => name !== "favicon.ico").sort(),
                ["index.html", "loop.wasm", "perry-host.js"]);
        });
    });
});
