// What the page, not WASI, provides to a program: fetch, time zone and locale, devtools
// and localStorage.
import assert from "node:assert/strict";
import { describe, test } from "node:test";
import { join } from "node:path";
import { compile, eachEngine, program, repo, until, workspace } from "./harness.mjs";

const exited = page => page.locator("html[data-exit-code]").getAttribute("data-exit-code", { timeout: 30000 });

describe("fetch", () => {
    const root = workspace();
    const local = compile(root, program("page-fetch.ts"));
    const docs = compile(root, join(repo, "docs/examples/getting-started/async_fetch.ts"));

    eachEngine(({ open }) => {
        test("goes through the page without stopping timers", async t => {
            let sent;
            const { page } = await open(t, local, { routes: {
                "**/data.json": route => {
                    const request = route.request();
                    sent = [request.method(), request.headers()["x-perry"], request.postData()];
                    return new Promise(resolve => setTimeout(resolve, 300))
                        .then(() => route.fulfill({ contentType: "application/json", body: '{"name":"perry"}' }));
                },
                "**/never": () => {},
                "**/offline": route => route.abort(),
            } });
            await until(page.printed,
                "timer while fetching\n200 true application/json\nperry\nAbortError\nfetch failed\n");
            assert.deepEqual(sent, ["POST", "yes", "ping"]);
            assert.equal(await exited(page), "0");
        });

        test("runs the documented async_fetch example", async t => {
            const { page } = await open(t, docs, { routes: {
                "https://httpbin.org/get": route => route.fulfill({
                    headers: { "access-control-allow-origin": "*" }, body: '{"origin":"203.0.113.7"}',
                }),
            } });
            await until(page.printed, "Your IP: 203.0.113.7\n");
        });
    });
});

describe("time zone and locale", () => {
    const dir = compile(workspace(), program("page-zone.ts"));

    eachEngine(({ open }) => {
        test("are the browser's", async t => {
            const { page } = await open(t, dir, { context: { timezoneId: "Asia/Kolkata", locale: "fr-FR" } });
            await until(page.printed,
                "17 30 -330\n2026-07-15T06:30:00.000Z\nAsia/Kolkata\nfr-FR fr-FR\n5:30:00 PM\n05:30 PM\nThu Jan 15 2026 17:30:00 GMT+0530\n");
        });
    });
});

describe("console", () => {
    const dir = compile(workspace(), program("page-console.ts"));

    eachEngine(({ open }) => {
        test("writes to devtools, not the page", async t => {
            const messages = [];
            const { page } = await open(t, dir);
            assert.equal(await exited(page), "0");
            page.on("console", message => messages.push([message.type(), message.text()]));
            await page.reload();
            await until(() => JSON.stringify(messages.sort()), JSON.stringify([
                ["error", "to the error log"], ["log", "no newline"], ["log", "to the log"],
            ]));
            assert.equal(await exited(page), "0");
            assert.equal(await page.locator("body").innerText(), "");
        });
    });
});

describe("localStorage", () => {
    const dir = compile(workspace(), program("page-storage.ts"));

    eachEngine(({ open }) => {
        test("persists across a reload, in the page's own storage", async t => {
            const { page } = await open(t, dir);
            await until(page.printed, "1 3 gone,kept,visits\nünï 🙂\n");
            await page.reload();
            await until(page.printed, "1 3 gone,kept,visits\nünï 🙂\n2 2 kept,visits\nünï 🙂\n");
            assert.deepEqual(await page.evaluate(() => [{ ...localStorage }, sessionStorage.length]),
                [{ visits: "2", kept: "ünï 🙂" }, 0]);
        });
    });
});
