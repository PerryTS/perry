// `perry run web`: compile, serve on loopback, and run in a browser until interrupted.
import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readdirSync } from "node:fs";
import { request } from "node:http";
import { join } from "node:path";
import { after, before, describe, test } from "node:test";
import { compiler, eachEngine, program, until, workspace } from "./harness.mjs";

/** Starts `perry run web` on a copy of `source`; resolves with the child and its serving record. */
async function run(root, source, flags = []) {
    copyFileSync(program(source), join(root, source));
    const child = spawn(compiler, ["--format", "json", "run", "web", source, ...flags], {
        cwd: root, stdio: ["ignore", "pipe", "pipe"],
    });
    let text = "", errors = "";
    child.stderr.on("data", chunk => errors += chunk);
    const exited = new Promise(resolve => child.once("exit", (code, signal) => resolve({ code, signal })));
    const record = await new Promise((resolve, reject) => {
        child.stdout.on("data", chunk => {
            text += chunk;
            // The last element is a line still being written.
            const line = text.split("\n").slice(0, -1).find(line => line.startsWith("{") && line.includes('"url"'));
            if (line) resolve(JSON.parse(line));
        });
        exited.then(() => reject(new Error(`perry run exited before serving: ${errors || text}`)));
    });
    return { child, exited, record };
}

const send = (url, { method = "GET", path = "/", host } = {}) => new Promise((resolve, reject) => {
    const { hostname, port } = new URL(url);
    const headers = host ? { host } : {};
    request({ hostname, port, method, path, headers }, response => {
        const parts = [];
        response.on("data", part => parts.push(part));
        response.on("end", () => resolve({ status: response.statusCode, headers: response.headers, body: Buffer.concat(parts) }));
    }).on("error", reject).end();
});

describe("perry run web-runtime", () => {
    const root = workspace();
    let served;
    before(async () => { served = await run(root, "run-page.ts"); });
    after(async () => {
        const { child, exited } = served ?? {};
        if (!child || child.exitCode !== null || child.signalCode !== null) return;
        // An interrupt lets perry remove its directory; a hung child is forced after the timeout.
        child.kill("SIGINT");
        const timer = setTimeout(() => child.kill("SIGKILL"), 10_000);
        await exited;
        clearTimeout(timer);
    });
    eachEngine(({ newPage }) => {
        test("serves the page it compiled, and a browser runs it", async t => {
            assert.match(served.record.url, /^http:\/\/127\.0\.0\.1:\d+\/$/);
            const page = await newPage(t);
            await page.goto(served.record.url);
            await until(page.printed, "ran\n200 text/html; charset=utf-8\n");
        });
    });

    test("answers only GET and HEAD, with the right types, under its directory", async () => {
        const { url, directory } = served.record;
        assert.equal(new URL(url).hostname, "127.0.0.1");
        const wasm = await send(url, { path: "/run-page.wasm" });
        assert.deepEqual([wasm.status, wasm.headers["content-type"]], [200, "application/wasm"]);
        const host = await send(url, { path: "/perry-host.js" });
        assert.equal(host.headers["content-type"], "text/javascript; charset=utf-8");
        const head = await send(url, { method: "HEAD", path: "/run-page.wasm" });
        assert.deepEqual([head.status, head.body.length, Number(head.headers["content-length"])], [200, 0, wasm.body.length]);
        const post = await send(url, { method: "POST", path: "/index.html" });
        assert.deepEqual([post.status, post.headers.allow], [405, "GET, HEAD"]);
        for (const path of ["/../run-page.ts", "/%2e%2e/run-page.ts", "/..%2frun-page.ts"]) {
            assert.equal((await send(url, { path })).status, 403, path);
        }
        assert.equal((await send(url, { host: "evil.example" })).status, 403);
        assert.ok(existsSync(directory));
    });

    test("an interrupt sent as soon as the record appears still removes the directory", { skip: process.platform === "win32" }, async () => {
        const { child, exited, record } = await run(root, "run-page.ts");
        child.kill("SIGINT");
        assert.deepEqual(await exited, { code: 0, signal: null });
        assert.equal(existsSync(record.directory), false);
    });

    test("stops on interrupt and removes its directory", { skip: process.platform === "win32" }, async () => {
        const { child, exited, record } = served;
        child.kill("SIGINT");
        assert.deepEqual(await exited, { code: 0, signal: null });
        assert.equal(existsSync(record.directory), false);
    });

    // `group` signals the whole process group, as a terminal's Ctrl-C does: the link step dies too.
    for (const group of [false, true]) {
        test(`an interrupt${group ? " to the process group" : ""} while the page compiles removes the directory and ends by the signal`, { skip: process.platform === "win32" }, async t => {
            const scratch = join(root, group ? "scratch-group" : "scratch");
            mkdirSync(scratch);
            const pages = () => readdirSync(scratch).filter(name => name.startsWith("perry-run-web-runtime-"));
            const child = spawn(compiler, ["--format", "json", "run", "web", "run-page.ts"], {
                cwd: root, stdio: "ignore", detached: group, env: { ...process.env, TMPDIR: scratch },
            });
            const exited = new Promise(resolve => child.once("exit", (code, signal) => resolve({ code, signal })));
            t.after(() => {
                if (child.exitCode === null && child.signalCode === null) process.kill(group ? -child.pid : child.pid, "SIGKILL");
            });
            await until(() => pages().length, 1);
            process.kill(group ? -child.pid : child.pid, "SIGINT");
            assert.deepEqual(await exited, { code: null, signal: "SIGINT" });
            assert.deepEqual(pages(), []);
        });
    }
});
