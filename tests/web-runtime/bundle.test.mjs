// The generated bundle of a console program, under the browser, Node and Wasmtime.
// Needs `wasmtime` on PATH, or WASMTIME.
import assert from "node:assert/strict";
import { execFile, spawnSync } from "node:child_process";
import { copyFileSync, readdirSync, readFileSync, unlinkSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { createServer as createNet } from "node:net";
import { join } from "node:path";
import { describe, test } from "node:test";
import { promisify } from "node:util";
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

    test("fetch under Node answers as Node does, over a pipe that is not a terminal", async t => {
        const served = createServer((_, response) => response.end("over node"));
        const oversized = createNet(socket => {
            socket.on("error", () => {});
            socket.end(`HTTP/1.1 200 OK\r\nX: ${"a".repeat(20000)}\r\n\r\n`);
        });
        const closed = createServer();
        const redirecting = createServer((_, response) => response.writeHead(302, { location: "/again" }).end());
        const listen = server => new Promise(resolve => server.listen(0, "127.0.0.1", resolve));
        await Promise.all([served, oversized, closed, redirecting].map(listen));
        const url = server => `http://127.0.0.1:${server.address().port}/`;
        const urls = [url(served), url(closed), url(oversized), url(redirecting)];
        await new Promise(resolve => closed.close(resolve));
        t.after(() => { served.close(); oversized.close(); redirecting.close(); });
        const host = join(compile(root, program("node-fetch.ts")), "perry-host.js");
        const exec = promisify(execFile);
        const ours = (await exec(process.execPath, [host, ...urls], { timeout: 30000 })).stdout;
        const node = (await exec(process.execPath, [program("node-fetch.ts"), ...urls], { timeout: 30000 })).stdout;
        assert.equal(ours, node);
        assert.match(ours, /closed .*ECONNREFUSED connect\n/);
        assert.match(ours, /oversized .*UND_ERR_HEADERS_OVERFLOW/);
        assert.match(ours, /redirect error TypeError fetch failed unexpected redirect undefined undefined\n/);
        assert.match(ours, /redirect limit TypeError fetch failed redirect count exceeded undefined undefined\n/);
    });

    test("a program exit ends a response that is still streaming", async t => {
        const server = createServer((_, response) => { response.write("first"); });
        await new Promise(resolve => server.listen(0, "127.0.0.1", resolve));
        t.after(() => { server.closeAllConnections(); server.close(); });
        const host = join(compile(root, program("stream-exit.ts")), "perry-host.js");
        const url = `http://127.0.0.1:${server.address().port}/`;
        const result = await promisify(execFile)(process.execPath, [host, url], { timeout: 15000 })
            .catch(error => error);
        assert.deepEqual([result.code, result.killed, result.stdout], [7, false, "head\n"]);
    });

    test("an answer that arrives during a synchronous sleep does not cut it short", async t => {
        const server = createServer((_, response) => setTimeout(() => response.end("late"), 50));
        await new Promise(resolve => server.listen(0, "127.0.0.1", resolve));
        t.after(() => server.close());
        const host = join(compile(root, program("sleep-fetch.ts")), "perry-host.js");
        const url = `http://127.0.0.1:${server.address().port}/`;
        const { stdout } = await promisify(execFile)(process.execPath, [host, url], { timeout: 30000 });
        assert.equal(stdout, "true\n200\n");
    });

    test("a response cuts the event loop's park short", async t => {
        const server = createServer((_, response) => response.end("fast"));
        await new Promise(resolve => server.listen(0, "127.0.0.1", resolve));
        t.after(() => server.close());
        const host = join(compile(root, program("park-fetch.ts")), "perry-host.js");
        const url = `http://127.0.0.1:${server.address().port}/`;
        const { stdout } = await promisify(execFile)(process.execPath, [host, url], { timeout: 30000 });
        assert.equal(stdout, "200 true\n");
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
        const result = spawnSync(compiler, ["compile", "other.ts", "--target", "web-legacy", "--brotli", "-o", "other"],
            { cwd: root, encoding: "utf8", timeout: 30000 });
        assert.notEqual(result.status, 0);
        assert.match(result.stderr, /--brotli only applies to --target web,/);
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
