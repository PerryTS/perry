// Bindings made in a ForEach row die with the row, for both forms.
import assert from "node:assert/strict";
import { describe, test } from "node:test";
import { compile, eachEngine, program, until, workspace } from "./harness.mjs";

const click = (page, name) => page.getByRole("button", { name, exact: true }).evaluate(button => button.click());
// The lines a bump printed, in order, once it printed `last`.
const bump = async (page, last) => {
    const from = page.printed().length;
    await click(page, "bump");
    await until(() => page.printed().slice(from).includes(last), true);
    return page.printed().slice(from).trim().split("\n");
};
// Counts the text writes the program makes, one per live text binding that a set reaches.
const countWrites = () => {
    globalThis.__writes = 0;
    const instantiate = WebAssembly.instantiate;
    WebAssembly.instantiate = (source, imports) => {
        const env = imports?.env, write = env?.perry_ui_text_set_string;
        if (write) env.perry_ui_text_set_string = (...args) => (__writes++, write(...args));
        return instantiate.call(WebAssembly, source, imports);
    };
};
const writesOf = async (page, last) => {
    await page.evaluate(() => { __writes = 0; });
    await bump(page, last);
    return page.evaluate(() => __writes);
};
const texts = page => page.locator("#perry-root span").allInnerTexts();

describe("row-owned bindings", () => {
    const dir = compile(workspace(), program("foreach-owned.ts"));

    eachEngine(({ open }) => {
        test("a discarded row's onChange stops, a surviving row's keeps running", async t => {
            const { page } = await open(t, dir);
            await page.getByText("key 3 v0").waitFor();
            // The top-level listener already dropped key 2 during this bump.
            assert.deepEqual(await bump(page, "inner 1"), ["key 1", "key 3", "count 0", "count 1", "inner 0", "inner 1"]);
            await click(page, "rerender count");
            await page.getByText("count 0 v1").waitFor();
            await until(async () => (await texts(page)).filter(s => s.startsWith("count")), ["count 0 v1"]);
            // Only the pass now on screen listens.
            assert.deepEqual(await bump(page, "inner 0"), ["key 1", "key 3", "count 0", "inner 0"]);
        });

        test("a pass replaced while it renders stops and leaves nothing bound", async t => {
            const { page } = await open(t, dir);
            await page.getByText("key 3 v0").waitFor();
            await click(page, "grow self");
            await page.getByText("key 3 v0").waitFor();
            assert.deepEqual((await texts(page)).filter(s => s.startsWith("self")), []);
            const from = page.printed().length;
            await click(page, "bump other");
            await click(page, "bump");
            await until(() => page.printed().slice(from).includes("inner 1"), true);
            assert.ok(!page.printed().slice(from).includes("self"), "no listener of the replaced pass runs");
        });

        test("a nested ForEach goes with its outer row", async t => {
            const { page } = await open(t, dir);
            await page.getByText("inner 1").waitFor();
            await click(page, "drop nested");
            await until(async () => (await texts(page)).filter(s => s.startsWith("inner")), []);
            const lines = await bump(page, "count 1");
            assert.ok(!lines.some(line => line.startsWith("inner")), lines.join());
        });

        test("a keyed ForEach inside a count row goes with the row's pass", async t => {
            const { page } = await open(t, dir);
            await page.getByText("deep 2").waitFor();
            const bumpOther = async last => {
                const from = page.printed().length;
                await click(page, "bump other");
                await until(() => page.printed().slice(from).includes(last), true);
                return page.printed().slice(from).trim().split("\n");
            };
            assert.deepEqual(await bumpOther("deep 2"), ["deep 1", "deep 2"]);
            await click(page, "drop wrap");
            await until(async () => (await texts(page)).filter(s => s.startsWith("deep")), []);
            await click(page, "bump other");
            await click(page, "redo wrap");
            await page.getByText("deep 2").waitFor();
            // Only the new pass listens: the old rows' listeners ended with the old pass.
            assert.deepEqual(await bumpOther("deep 2"), ["deep 1", "deep 2"]);
        });

        test("a keyed host whose first paint throws still ends with its count row", async t => {
            const { page } = await open(t, dir);
            await page.getByText("deep 2").waitFor();
            await click(page, "show wrap2");
            await until(() => page.printed().includes("caught wrap2"), true);
            await click(page, "hide wrap2");
            await click(page, "bump deep2");
            const from = page.printed().length;
            await click(page, "bump other");
            await until(() => page.printed().slice(from).includes("deep 2"), true);
            assert.ok(!page.printed().includes("r2 5"), "the discarded host painted again");
        });

        test("disposal during the notification calls no discarded listener and skips no live one", async t => {
            const { page } = await open(t, dir);
            await page.getByText("key 2 v0").waitFor();
            // Listener 0 removes key 2 before key 2's own listener comes up.
            const lines = await bump(page, "count 1");
            assert.deepEqual(lines.filter(line => line.startsWith("key")), ["key 1", "key 3"]);
        });

        test("1,000 add and remove cycles leave one binding per live row", async t => {
            const { page } = await open(t, dir, { init: countWrites });
            await page.getByText("key 3 v0").waitFor();
            // The first bump also drops key 2; measure the one after it.
            await bump(page, "inner 1");
            const baseline = await writesOf(page, "inner 1");
            await click(page, "cycle");
            await page.getByText("count 1 v2").waitFor();
            await until(async () => (await texts(page)).filter(s => s.startsWith("key")), ["key 1 v2", "key 3 v2"]);
            assert.deepEqual(await bump(page, "inner 1"), ["key 1", "key 3", "count 0", "count 1", "inner 0", "inner 1"]);
            assert.equal(await writesOf(page, "inner 1"), baseline);
        });
    });
});
