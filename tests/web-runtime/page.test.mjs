// What the page, not WASI, provides to a program: fetch, time zone and locale, devtools
// and localStorage, and perry/system.
import assert from "node:assert/strict";
import { describe, test } from "node:test";
import { join } from "node:path";
import { compile, eachEngine, program, repo, until, workspace } from "./harness.mjs";

const exited = page => page.locator("html[data-exit-code]").getAttribute("data-exit-code", { timeout: 30000 });

describe("fetch", () => {
    const root = workspace();
    const local = compile(root, program("page-fetch.ts"));
    const park = compile(root, program("page-park.ts"));
    const docs = compile(root, join(repo, "docs/examples/getting-started/async_fetch.ts"));

    eachEngine(({ open }) => {
        test("goes through the page without stopping timers", async t => {
            let sent;
            const { page } = await open(t, local, { tolerate: /access control checks/, routes: {
                "**/data.json": route => {
                    const request = route.request();
                    sent = [request.method(), request.headers()["x-perry"], request.postData()];
                    return new Promise(resolve => setTimeout(resolve, 300))
                        .then(() => route.fulfill({ contentType: "application/json", body: '{"name":"perry"}' }));
                },
                "**/never": () => {},
                "**/offline": route => route.abort(),
            } });
            // The engine reports an unsupported scheme on the console by itself.
            const own = () => page.printed().split("\n").filter(line => !/perry-custom|Cross origin/.test(line)).join("\n");
            await until(own,
                "timer while fetching\n200 true application/json\nperry\nAbortError\nfetch failed ERR_WEB_FETCH\ninline\nbad port undefined\nERR_WEB_FETCH\n");
            assert.deepEqual(sent, ["POST", "yes", "ping"]);
            assert.equal(await exited(page), "0");
        });

        test("a response cuts the event loop's park short", async t => {
            const { page } = await open(t, park, { routes: {
                "**/data.json": route => route.fulfill({ contentType: "application/json", body: "{}" }),
            } });
            await until(page.printed, "200 true\n");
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

describe("loading the module", () => {
    // --no-auto-optimize: a program of constant text gets a small host of its own otherwise.
    const dir = compile(workspace(), program("page-load.ts"), { args: ["--no-cache", "--no-auto-optimize"] });
    const countStreaming = () => {
        const compileStreaming = WebAssembly.compileStreaming;
        globalThis.streamed = 0;
        WebAssembly.compileStreaming = source => (globalThis.streamed++, compileStreaming(source));
    };

    eachEngine(({ open }) => {
        test("streams only an exact application/wasm, and compiles the bytes under any other Content-Type", async t => {
            for (const [type, streamed] of [["application/wasm", 1], ["application/octet-stream", 0], ["application/wasm; charset=utf-8", 0]]) {
                const { page } = await open(t, dir, { init: countStreaming, routes: {
                    "**/*.wasm": async route => {
                        const response = await route.fetch();
                        return route.fulfill({ response, headers: { ...response.headers(), "content-type": type } });
                    },
                } });
                await until(page.printed, "loaded\n");
                assert.equal(await exited(page), "0", type);
                assert.equal(await page.evaluate(() => globalThis.streamed), streamed, type);
            }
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

describe("perry/system", () => {
    const root = workspace();
    const local = compile(root, program("page-system.ts"));
    const quota = compile(root, program("page-quota.ts"));
    const native = compile(root, program("page-native.ts"));
    const preferences = compile(root, program("page-preferences.ts"));
    const docs = ["system/snippets.ts", "platforms/macos_system.ts"]
        .map(name => compile(root, join(repo, "docs/examples", name)));

    // Records what would leave the page.
    const record = () => {
        const calls = window.calls = [];
        window.open = (...args) => void calls.push(["open", ...args]);
        navigator.share = data => (calls.push(["share", data]), Promise.resolve());
        navigator.vibrate = pattern => (calls.push(["vibrate", pattern]), true);
        window.Notification = class {
            static permission = "default";
            static requestPermission() { return Promise.resolve("granted"); }
            constructor(title, options) { calls.push(["notify", title, options.body]); }
        };
    };

    eachEngine(({ open }) => {
        test("is answered by the page", async t => {
            const { page } = await open(t, local, { init: record, context: { colorScheme: "dark" } });
            const after = 'theme=[dark] size=number gone=[undefined]\ndark=true idiom=desktop\n';
            await until(page.printed, "theme=[undefined] size=[undefined] token=[undefined]\n" + after);
            assert.equal(await exited(page), "0");
            assert.deepEqual(await page.evaluate(() => window.calls), [
                ["open", "https://example.com/a", "_blank"],
                ["share", { url: "https://example.com/b", title: "Title" }],
                ["share", { url: "https://example.com/c" }],
                ["vibrate", [50, 80, 50]],
                ["vibrate", 10],
                ["notify", "Done", "All built"],
            ]);
            await page.reload();
            await until(page.printed,
                "theme=[undefined] size=[undefined] token=[undefined]\n" + after + "theme=[dark] size=[14] token=[s3cr3t 🙂]\n" + after);
            assert.deepEqual(await page.evaluate(() => ({ ...localStorage })),
                { theme: "dark", size: "\u0001n14", __pk_token: "s3cr3t 🙂" });
        });

        // What the native hosts return, one function per test.
        const answers = async (t, options, prefix) => {
            const { page } = await open(t, native, options);
            await until(() => page.printed().includes("waveform "), true);
            return { page, lines: page.printed().split("\n").filter(line => line.startsWith(prefix)) };
        };

        test("getLocale is the language without its region", async t => {
            const { lines } = await answers(t, { context: { locale: "fr-CA" } }, "locale ");
            assert.deepEqual(lines, ["locale fr"]);
        });

        test("getDeviceModel is the model the browser names, or its platform", async t => {
            const named = () => Object.defineProperty(navigator, "userAgentData", { value: {
                platform: "Android", getHighEntropyValues: async () => ({ model: "Pixel 7" }),
            } });
            assert.deepEqual((await answers(t, { init: named }, "model ")).lines, ["model Pixel 7"]);
            const unnamed = () => {
                Object.defineProperty(navigator, "userAgentData", { value: undefined });
                Object.defineProperty(navigator, "platform", { value: "iPhone" });
            };
            assert.deepEqual((await answers(t, { init: unnamed }, "model ")).lines, ["model iPhone"]);
        });

        test("preferencesGet keeps the stored type, or is undefined", async t => {
            const { page, lines } = await answers(t, {}, "preference ");
            assert.deepEqual(lines, ["preference undefined:undefined", "preference number:14.5",
                "preference string:big", "preference number:3"]);
            await page.reload();
            await until(() => page.printed().split("\n").filter(line => line === "preference number:3").length, 3);
        });

        test("preferences keep one entry per key, and read the previous layout", async t => {
            const { page } = await open(t, preferences, { init: () => localStorage.setItem("__pn_old", "7") });
            await until(page.printed,
                'old number:7\nsize number:3\n__pn_size string:"big"\nmarked string:"\\u0001n5"\n');
        });

        test("keychainGet is undefined for a missing key", async t => {
            const { lines } = await answers(t, {}, "keychain ");
            assert.deepEqual(lines, ["keychain undefined:undefined", "keychain string:"]);
        });

        test("audioGetLevel is a number while nothing records", async t => {
            assert.deepEqual((await answers(t, {}, "level ")).lines, ["level number:0"]);
        });

        test("audioGetPeak is a number while nothing records", async t => {
            assert.deepEqual((await answers(t, {}, "peak ")).lines, ["peak number:0"]);
        });

        test("audioGetWaveform is silence while nothing records", async t => {
            assert.deepEqual((await answers(t, {}, "waveform ")).lines, ["waveform [0,0,0] 256"]);
        });

        test("reports a narrow touch screen as a phone", async t => {
            const { page } = await open(t, local, {
                init: record, context: { hasTouch: true, isMobile: true, viewport: { width: 390, height: 844 } },
            });
            await until(() => page.printed().includes("dark=false idiom=phone\n"), true);
        });

        test("keeps storage usable after a full quota, and only the keychain is silent", async t => {
            const { page } = await open(t, quota);
            await until(page.printed,
                "keychain threw=[] stored=[undefined]\nQuotaExceededError\nQuotaExceededError\nafter=1 length=1\n");
            assert.equal(await exited(page), "0");
        });

        test("runs the documented examples", async t => {
            for (const [dir, line] of [[docs[0], "saved theme: dark\n"], [docs[1], "darkMode=false val=value\n"]]) {
                const { page } = await open(t, dir, { init: record });
                await until(() => page.printed().includes(line), true);
            }
        });
    });
});

describe("a browser without JSPI", () => {
    const root = workspace();
    const dir = compile(root, program("run-page.ts"));

    eachEngine(({ open }) => {
        test("names the minimum versions in plain words", async t => {
            const { page } = await open(t, dir, {
                init: () => { delete WebAssembly.Suspending; delete WebAssembly.promising; },
            });
            assert.equal(await exited(page), "1");
            const shown = await page.locator("#output").textContent();
            assert.match(shown, /Chrome or Edge 137 or later, Firefox 153 or later, or Safari 27 or later/);
        });
    });
});
