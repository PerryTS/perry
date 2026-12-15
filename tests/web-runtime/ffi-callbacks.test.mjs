// A function of the program reaches the page as a function the page can call.
import assert from "node:assert/strict";
import { describe, test } from "node:test";

import { compile, eachEngine, program, until, workspace } from "./harness.mjs";

const SYNC = `10 21 32
2 true function
true true 42
function clicked 1 2 true x
RangeError: bad range
{"code":7}
TypeError: wrong type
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
        host_props: v => [typeof v.onClick, v.onClick(), v.nested.f(), v.list[0](), v.text === "﷐mark", v.label].join(" "),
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
    globalThis.__ffiImports = { host_keep: fn => { window.kept = fn; } };
    Object.defineProperty(navigator, "permissions", { value: { query: async () => ({ state: "granted" }) } });
    Object.defineProperty(navigator, "clipboard", { value: { readText: () => new Promise(resolve => {
        window.reading = true;
        window.finishRead = () => resolve("late");
    }) } });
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

        test("a call while the program is suspended waits until it resumes", async t => {
            const { page } = await open(t, suspended, { init: suspendStubs });
            await page.getByRole("button", { name: "paste" }).click();
            await page.waitForFunction(() => window.reading);
            assert.equal(await page.evaluate(() => String(window.kept(21))), "undefined");
            await page.evaluate(() => window.finishRead());
            await until(page.printed, "paste=late\ncalled 21\n");
            assert.equal(await page.evaluate(() => window.kept(4)), 8);
            await until(page.printed, "paste=late\ncalled 21\ncalled 4\n");
        });

        test("a function the page collected releases its closure", async t => {
            const { page } = await open(t, release, { init: releaseStubs });
            await until(page.printed, "handed out\n");
            // Only Chromium lets a test collect the page's garbage on demand.
            if (page.context().browser().browserType().name() !== "chromium") return;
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
