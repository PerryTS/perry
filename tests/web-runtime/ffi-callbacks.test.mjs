// A function of the program reaches the page as a function the page can call.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { join } from "node:path";
import { describe, test } from "node:test";

import { compile, eachEngine, program, until, workspace } from "./harness.mjs";

const SYNC = `10 21 32
2 true function
true true 42
function clicked 1 2 true x
RangeError: bad range
{"code":7}
TypeError: wrong type
TypeError: Converting circular structure to JSON
TypeError: Converting circular structure to JSON
RangeError: no copy
caught true through the page
count 2 5 5
main done
`;

function syncStubs() {
    const kept = {};
    globalThis.__ffiImports = {
        host_map: (items, fn) => items.map(fn).join(" "),
        host_shape: fn => {
            const self = {};
            return [fn.length, fn.call(self, 1, 2) === self, typeof fn].join(" ");
        },
        host_same: (a, b) => typeof a === "function" && a === b,
        host_echo: value => value,
        host_props: v => [typeof v.onClick, v.onClick(), v.nested.f(), v.list[0](), v.text === "\uFDD0mark", v.label].join(" "),
        host_catch: fn => {
            try {
                fn();
                return "no throw";
            } catch (e) {
                return e instanceof Error ? e.constructor.name + ": " + e.message : JSON.stringify(e);
            }
        },
        host_call: fn => fn(),
        host_throws: () => { throw new TypeError("wrong type"); },
        host_keep: (name, fn) => { kept[name] = fn; },
        host_run: (name, arg) => kept[name](arg),
    };
}

function eventStubs() {
    globalThis.__ffiImports = {
        host_button: (label, onClick) => {
            const button = document.createElement("button");
            button.textContent = label;
            button.addEventListener("click", onClick);
            document.body.append(button);
        },
        host_later: (ms, fn) => setTimeout(fn, ms),
    };
}

// A clipboard read that waits until the test lets it finish.
function suspendStubs() {
    globalThis.__ffiImports = {
        host_keep: fn => { window.kept = fn; },
        host_map: (items, fn) => items.map(n => fn(n)).join(" "),
    };
    Object.defineProperty(navigator, "permissions", { value: { query: async () => ({ state: "granted" }) } });
    Object.defineProperty(navigator, "clipboard", { value: { readText: () => new Promise(resolve => {
        window.reading = true;
        window.finishRead = () => resolve("late");
    }) } });
}

function awaitStubs() {
    globalThis.__ffiImports = { host_keep: fn => { window.kept = fn; }, host_once: fn => { window.once = fn; } };
}

function exitStubs(mode) {
    globalThis.__ffiImports = {
        host_mode: () => mode,
        host_try: fn => { try { fn(); } catch {} },
        host_later: fn => setTimeout(() => { try { fn(); } catch {} }, 50),
    };
}

function releaseStubs() {
    globalThis.__ffiImports = { host_drop: fn => { fn(); } };
}

describe("program functions on the page", () => {
    const root = workspace();
    const sync = compile(root, program("ffi-callbacks.ts"));
    const events = compile(root, program("ffi-callback-events.ts"));
    const release = compile(root, program("ffi-callback-release.ts"));
    const suspended = compile(root, program("ffi-callback-suspended.ts"));

    const awaiting = compile(root, program("ffi-callback-await.ts"));
    const exit = compile(root, program("ffi-callback-exit.ts"));

    test("Node reports the exit of a call and does not wait for one", () => {
        for (const [mode, code] of [["nested", 3], ["waiting", 4], ["idle", 5], ["result", 8], ["kept", 7]]) {
            const stubs = "data:text/javascript," + encodeURIComponent(
                mode === "kept" ? `(${exitStubs})("idle"); __ffiImports.host_later = fn => { globalThis.kept = fn; };`
                    : `(${exitStubs})("${mode}")`);
            const result = spawnSync(process.execPath, ["--import", stubs, join(exit, "perry-host.js")],
                { encoding: "utf8", timeout: 30000 });
            assert.deepEqual([result.status, result.stdout, result.stderr], [code, "", ""], mode);
        }
    });

    eachEngine(({ open }) => {
        test("the page calls them during an import, with values, this and errors", async t => {
            const { page } = await open(t, sync, { init: syncStubs });
            await page.locator('html[data-exit-code="0"]').waitFor({ state: "attached" });
            await until(page.printed, SYNC);
        });

        test("the page calls them from its own event loop", async t => {
            const csp = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self'";
            const { page } = await open(t, events, { init: eventStubs, csp });
            await until(page.printed, "later\n");
            await page.getByRole("button", { name: "press" }).click();
            await until(page.printed, "later\nclicked 1\nmicrotask 1\ntimer 1\n");
            await page.getByRole("button", { name: "press" }).click();
            await until(page.printed, "later\nclicked 1\nmicrotask 1\ntimer 1\nclicked 2\nmicrotask 2\ntimer 2\n");
        });

        test("the page calls them while the program waits in a host call", async t => {
            const { page } = await open(t, suspended, { init: suspendStubs });
            await page.getByRole("button", { name: "paste" }).click();
            await page.waitForFunction(() => window.reading);
            assert.equal(await page.evaluate(() => window.kept(21)), 42);
            await page.evaluate(() => window.finishRead());
            await until(page.printed, "called 21\npaste=late\n2 4\n");
            assert.equal(await page.evaluate(() => window.kept(4)), 8);
            await until(page.printed, "called 21\npaste=late\n2 4\ncalled 4\n");
        });

        test("the page calls them during a top-level await, and settles it", async t => {
            const { page } = await open(t, awaiting, { init: awaitStubs });
            await page.waitForFunction(() => window.kept);
            assert.equal(await page.evaluate(() => window.kept(21)), 42);
            const printed = "microtask 21\nresumed after 21\ntimer 21\n";
            await until(() => page.printed().split("\n").sort(), printed.split("\n").sort());
            await page.evaluate(() => window.once("from the page"));
            await until(() => page.printed().endsWith("\nfrom the page\n"), true);
        });

        for (const [mode, code] of [["nested", 3], ["waiting", 4], ["idle", 5], ["result", 8]]) {
            test(`an exit in a call ends the program (${mode})`, async t => {
                const { page } = await open(t, exit, { init: `(${exitStubs})("${mode}")` });
                await page.locator(`html[data-exit-code="${code}"]`).waitFor({ state: "attached" });
                await page.waitForTimeout(1200);
                assert.equal(page.printed(), "");
            });
        }

        test("an exit or a wait in a call ends a perry/ui program", async t => {
            for (const [argument, code, message] of [[0, "6", ""], [-1, "1", "a function called by the page cannot wait"]]) {
                const { page } = await open(t, suspended, { init: suspendStubs });
                await page.getByRole("button", { name: "paste" }).waitFor();
                await page.evaluate(n => { try { window.kept(n); } catch {} }, argument);
                await page.locator(`html[data-exit-code="${code}"]`).waitFor({ state: "attached" });
                assert.ok(page.printed().includes(message) && !page.printed().includes("read "), page.printed());
                assert.equal(await page.evaluate(() => { try { window.kept(1); } catch (e) { return e.message; } }),
                    "web-runtime: the program has ended");
            }
        });

        test("an exit during a clipboard read never resumes the program", async t => {
            const { page } = await open(t, suspended, { init: suspendStubs });
            await page.getByRole("button", { name: "paste" }).click();
            await page.waitForFunction(() => window.reading);
            await page.evaluate(() => { try { window.kept(0); } catch {} });
            await page.locator('html[data-exit-code="6"]').waitFor({ state: "attached" });
            await page.evaluate(() => window.finishRead());
            await page.waitForTimeout(200);
            assert.equal(page.printed(), "");
        });

        test("a function the page collected releases its closure", async t => {
            const { page } = await open(t, release, { init: releaseStubs });
            await until(page.printed, "handed out\n");
            // Only Chromium lets a test collect the page's garbage on demand.
            if (page.context().browser().browserType().name() !== "chromium") return t.skip("no garbage collection on demand");
            const session = await page.context().newCDPSession(page);
            const deadline = Date.now() + 10000;
            while (!page.printed().includes("released") && Date.now() < deadline) {
                await session.send("HeapProfiler.collectGarbage");
                await new Promise(resolve => setTimeout(resolve, 50));
            }
            await until(page.printed, "handed out\nreleased\n");
        });
    });
});
