// Shared by the web-runtime browser tests: compile a program with `--target web-runtime`,
// serve the output on an ephemeral port and drive it with playwright-core.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { once } from "node:events";
import { copyFileSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { createServer } from "node:http";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { basename, extname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { isDeepStrictEqual } from "node:util";
import { after, before, describe } from "node:test";

// require, not import: NODE_PATH can then supply an install outside the worktree.
const { chromium, webkit } = createRequire(import.meta.url)("playwright-core");

export const repo = fileURLToPath(new URL("../../", import.meta.url));
export const program = name => fileURLToPath(new URL("programs/" + name, import.meta.url));
export const example = name => join(repo, "docs/examples/ui", name);

// The compiler runs from a temp directory, where relative overrides would miss.
export const compiler = resolve(process.env.PERRY_BIN || join(repo, "target/release/perry"));
if (process.env.PERRY_RUNTIME_DIR) {
    process.env.PERRY_RUNTIME_DIR = resolve(process.env.PERRY_RUNTIME_DIR);
}

/** A temp directory removed after the enclosing suite. */
export function workspace() {
    const root = mkdtempSync(join(tmpdir(), "perry-web-runtime-"));
    after(() => rmSync(root, { recursive: true, force: true }));
    return root;
}

/** Copies `source` into `root` and compiles it; returns the bundle directory. */
export function compile(root, source, { out = basename(source, ".ts"), args = ["--no-cache"], env } = {}) {
    const file = basename(source);
    copyFileSync(source, join(root, file));
    execFileSync(compiler, ["compile", file, "--target", "web-runtime", "-o", out, ...args], {
        cwd: root, timeout: 120000, stdio: ["ignore", "ignore", "pipe"], encoding: "utf8",
        env: { ...process.env, ...env },
    });
    return join(root, out);
}

const types = { ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm" };

async function serve(dir, csp) {
    const server = createServer((request, response) => {
        const name = basename(new URL(request.url, "http://localhost").pathname);
        let body;
        try {
            body = readFileSync(join(dir, name));
        } catch {
            return response.writeHead(404).end();
        }
        const headers = { "Content-Type": types[extname(name)], "Cache-Control": "no-store" };
        if (csp && name === "index.html") headers["Content-Security-Policy"] = csp;
        response.writeHead(200, headers).end(body);
    });
    server.listen(0, "127.0.0.1");
    await once(server, "listening");
    return server;
}

/** Registers `body(context)` once per engine, sharing one browser per engine. */
export function eachEngine(body) {
    for (const engine of [chromium, webkit]) {
        describe(engine.name(), () => {
            let browser;
            const servers = [], contexts = [];
            before(async () => browser = await engine.launch());
            after(async () => {
                await browser?.close();
                for (const server of servers) server.close();
            });

            /** A page in a fresh context that fails the test on any uncaught page error not matching `tolerate`. */
            async function newPage(t, options, tolerate) {
                const context = await browser.newContext({ serviceWorkers: "block", ...options });
                contexts.push(context);
                const page = await context.newPage();
                page.setDefaultTimeout(10000);
                const errors = [];
                page.on("pageerror", error => {
                    if (!tolerate?.test(error.message)) errors.push(error.message);
                });
                // What the program wrote to devtools, as a terminal would show it.
                const lines = [];
                page.on("console", message => {
                    if (message.location().url.endsWith("/perry-host.js")) lines.push(message.text() + "\n");
                });
                page.printed = () => lines.join("");
                t.after(async () => {
                    await context.close();
                    assert.deepEqual(errors, []);
                });
                return page;
            }

            /** Serves `dir` and returns `{ page, requested }` before or after navigating. */
            async function open(t, dir, { csp, init, context, tolerate, routes = {} } = {}) {
                const server = await serve(dir, csp);
                servers.push(server);
                const origin = "http://127.0.0.1:" + server.address().port;
                const page = await newPage(t, context, tolerate);
                const requested = [];
                // Nothing but the bundle itself may be fetched.
                await page.route("**/*", route => {
                    const url = new URL(route.request().url());
                    if (url.origin !== origin) return route.abort();
                    requested.push(url.pathname.slice(1));
                    return route.continue();
                });
                // Later routes win over the one above.
                for (const [url, handler] of Object.entries(routes)) await page.route(url, handler);
                if (init) await page.addInitScript(init);
                await page.goto(origin + "/index.html");
                return { page, requested };
            }

            body({ newPage, open });
        });
    }
}

/** Waits until `read()` returns `expected`, then asserts it. */
export async function until(read, expected, timeout = 10000) {
    const deadline = Date.now() + timeout;
    while (!isDeepStrictEqual(await read(), expected) && Date.now() < deadline) await new Promise(resolve => setTimeout(resolve, 20));
    assert.deepStrictEqual(await read(), expected);
}

/** Ends the program as closing the tab would, and waits for its exit status. */
export async function dispose(page) {
    await page.evaluate(() => dispatchEvent(new PageTransitionEvent("pagehide", { persisted: false })));
    await page.locator('html[data-exit-code="0"]').waitFor({ state: "attached" });
}

export async function assertStyles(locator, expected) {
    const actual = await locator.evaluate((element, properties) => {
        const css = getComputedStyle(element);
        return Object.fromEntries(properties.map(key => [key, css[key]]));
    }, Object.keys(expected));
    assert.deepEqual(actual, expected);
}
