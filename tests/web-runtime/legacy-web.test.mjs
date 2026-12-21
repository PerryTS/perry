// Programs from legacy-web issues closed when `--target web` moved to the web
// runtime (#16888): in Chromium and WebKit they print what Node prints.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { copyFileSync } from "node:fs";
import { join } from "node:path";
import { describe, test } from "node:test";
import { compile, eachEngine, program, until, workspace } from "./harness.mjs";

const exited = page => page.locator("html[data-exit-code]").getAttribute("data-exit-code", { timeout: 60000 });
const node = name => execFileSync(process.execPath, [program(name)], {
    cwd: program(""), encoding: "utf8", timeout: 30000, stdio: ["ignore", "pipe", "ignore"],
});

const root = workspace();
copyFileSync(program("legacy-data.json"), join(root, "legacy-data.json"));
const build = name => compile(root, program(`${name}.ts`));

for (const name of ["legacy-language", "legacy-builtins"]) {
    describe(name, () => {
        const dir = build(name);
        const expected = node(`${name}.ts`);
        eachEngine(({ open }) => {
            test("prints what Node prints", async t => {
                const { page } = await open(t, dir);
                assert.equal(await exited(page), "0");
                assert.equal(page.printed(), expected);
            });
        });
    });
}

// #15233: Node has no perry/thread, so the output is spelled out.
describe("legacy-thread", () => {
    const dir = build("legacy-thread");
    eachEngine(({ open }) => {
        test("parallelMap and spawn return their results", async t => {
            const { page } = await open(t, dir);
            await until(page.printed, '["2-3","3-5","4-7","5-9"]\n{"a":2,"s":"OK"}\n');
        });
    });
});

// #16588: millions of short-lived objects are reclaimed; a time bound, not a benchmark.
describe("legacy-churn", () => {
    const dir = build("legacy-churn");
    const expected = node("legacy-churn.ts");
    eachEngine(({ open }) => {
        test("allocation churn completes with Node's result", async t => {
            const start = Date.now();
            const { page } = await open(t, dir);
            assert.equal(await exited(page), "0");
            assert.equal(page.printed(), expected);
            assert.ok(Date.now() - start < 45000, `took ${Date.now() - start} ms`);
        });
    });
});

// #15459: an implemented perry/ui call reaches the page.
describe("legacy-ui", () => {
    const dir = build("legacy-ui");
    eachEngine(({ open }) => {
        test("widgetSetTooltip sets the element's title", async t => {
            const { page } = await open(t, dir);
            const label = page.getByText("hello", { exact: true });
            await label.waitFor();
            assert.equal(await label.getAttribute("title"), "tip");
            await until(page.printed, "ok\n");
        });
    });
});
