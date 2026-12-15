// Keyed ForEach: the reconcile is perry-ui's; this pins what the DOM shows.
import assert from "node:assert/strict";
import { describe, test } from "node:test";
import { compile, eachEngine, program, until, workspace } from "./harness.mjs";

const prefix = (page, name) => async () =>
    (await page.locator("#perry-root span").allInnerTexts()).filter(text => text.startsWith(name));
const items = page => prefix(page, "item ");
// A script click, so the focused row keeps focus as it would for a program-driven change.
const click = (page, name) => page.getByRole("button", { name, exact: true }).evaluate(button => button.click());
// Each row's text, input value and the mark `tag` put on its input.
const rows = page => page.evaluate(() =>
    [...document.querySelectorAll("#perry-root input")].map(input => [
        input.parentElement.querySelector("span").textContent, input.value, input.__mark ?? null]));
const tag = page => page.evaluate(() =>
    document.querySelectorAll("#perry-root input").forEach(input => {
        input.__mark = input.parentElement.querySelector("span").textContent.split(":")[1];
        input.value = "typed " + input.__mark;
    }));
const renders = page => page.printed().split("\n").filter(line => line.startsWith("render "));

// WebKit reveals a reinserted input's selection after the move; the last variant makes that reveal
// land 150 ms late, past any frame count.
const lateReveal = () => {
    delete Element.prototype.moveBefore;
    const insertBefore = Node.prototype.insertBefore;
    Node.prototype.insertBefore = function (...args) {
        const moved = args[0].contains(document.activeElement);
        const result = insertBefore.apply(this, args);
        if (moved) setTimeout(() => {
            const input = document.activeElement;
            if (input?.tagName === "INPUT") input.scrollLeft = 976;
        }, 150);
        return result;
    };
};

describe("keyed foreach", () => {
    const dir = compile(workspace(), program("foreach-keyed.ts"));

    eachEngine(({ open }) => {
        test("renders, appends, deletes, inserts, reorders, replaces and empties", async t => {
            const { page } = await open(t, dir);
            const list = items(page);
            await until(list, ["item 0:a", "item 1:b", "item 2:c"]);
            await click(page, "append");
            await until(list, ["item 0:a", "item 1:b", "item 2:c", "item 3:n5"]);
            await click(page, "delete first");
            await until(list, ["item 0:b", "item 1:c", "item 2:n5"]);
            await click(page, "insert middle");
            await until(list, ["item 0:b", "item 1:m6", "item 2:c", "item 3:n5"]);
            await click(page, "reverse");
            await until(list, ["item 0:n5", "item 1:c", "item 2:m6", "item 3:b"]);
            await click(page, "replace all");
            await until(list, ["item 0:r1", "item 1:r2"]);
            await click(page, "empty");
            await until(list, []);
            await click(page, "append");
            await until(list, ["item 0:n7"]);
        });

        test("a kept row keeps its element, input value and focus; only new keys render", async t => {
            const { page } = await open(t, dir);
            await until(items(page), ["item 0:a", "item 1:b", "item 2:c"]);
            await tag(page);
            const initial = renders(page).length;
            assert.equal(initial, 3);

            await page.locator("#perry-root input").nth(1).focus();
            await click(page, "append");
            await until(items(page), ["item 0:a", "item 1:b", "item 2:c", "item 3:n5"]);
            assert.equal(await page.evaluate(() => document.activeElement.__mark), "b");
            assert.equal(renders(page).length, initial + 1);

            await click(page, "reverse");
            await until(items(page), ["item 0:n5", "item 1:c", "item 2:b", "item 3:a"]);
            assert.deepEqual((await rows(page)).slice(1), [
                ["item 1:c", "typed c", "c"], ["item 2:b", "typed b", "b"], ["item 3:a", "typed a", "a"]]);
            assert.equal(renders(page).length, initial + 1);

            await click(page, "delete first");
            await until(items(page), ["item 0:c", "item 1:b", "item 2:a"]);
            assert.deepEqual(await rows(page), [
                ["item 0:c", "typed c", "c"], ["item 1:b", "typed b", "b"], ["item 2:a", "typed a", "a"]]);
            assert.equal(renders(page).length, initial + 1);
        });

        for (const [name, init] of [["moveBefore", undefined], ["reinsert", () => { delete Element.prototype.moveBefore; }], ["reinsert, late reveal", lateReveal]]) test(`a row the reconcile moves keeps focus, value, selection and scroll (${name})`, async t => {
            const { page } = await open(t, dir, { init });
            await until(items(page), ["item 0:a", "item 1:b", "item 2:c"]);
            await click(page, "append");
            await until(items(page), ["item 0:a", "item 1:b", "item 2:c", "item 3:n5"]);
            // Rotating the last row to the front moves only that row: a, b, c are the
            // longest increasing run and stay where they are.
            const state = () => page.evaluate(() => {
                const input = document.activeElement;
                return {
                    row: input.parentElement.querySelector("span")?.textContent,
                    value: input.value,
                    start: input.selectionStart,
                    end: input.selectionEnd,
                    scroll: input.scrollLeft,
                };
            });
            const events = await page.evaluate(() => {
                const input = document.querySelectorAll("#perry-root input")[3];
                input.value = "long text ".repeat(20);
                input.focus();
                input.setSelectionRange(150, 160);
                input.scrollLeft = 400;
                globalThis.__events = [];
                for (const type of ["focus", "blur", "focusin", "focusout"]) {
                    input.addEventListener(type, e => __events.push(e.type));
                }
                return input.scrollLeft;
            });
            assert.ok(events > 0, "the input scrolls");
            const before = await state();
            await click(page, "last first");
            await until(items(page), ["item 0:n5", "item 1:a", "item 2:b", "item 3:c"]);
            await new Promise(done => setTimeout(done, 400));
            assert.deepEqual(await state(), { ...before, row: "item 0:n5" });
            assert.deepEqual(await page.evaluate(() => globalThis.__events), [], "the input's own handlers saw no focus change");
        });

        test("a changed item or position updates the row's text without rendering it again", async t => {
            const { page } = await open(t, dir);
            await until(items(page), ["item 0:a", "item 1:b", "item 2:c"]);
            await tag(page);
            await click(page, "rename b");
            await until(items(page), ["item 0:a", "item 1:B", "item 2:c"]);
            assert.equal((await rows(page))[1][2], "b");
            await click(page, "delete first");
            await until(items(page), ["item 0:B", "item 1:c"]);
            assert.deepEqual(renders(page), ["render a", "render b", "render c"]);
        });

        test("a throwing key leaves the rows; a throwing render empties them; the next change renders", async t => {
            const { page } = await open(t, dir);
            const list = items(page);
            await until(list, ["item 0:a", "item 1:b", "item 2:c"]);
            await click(page, "throw key");
            await until(() => page.printed().includes("caught key"), true);
            await until(list, ["item 0:a", "item 1:b", "item 2:c"]);

            // The state keeps the list the throwing key refused.
            await click(page, "replace all");
            await until(list, ["item 0:r1", "item 1:r2"]);

            await click(page, "throw render");
            await until(() => page.printed().includes("caught render"), true);
            await until(list, []);

            await click(page, "replace all");
            await until(list, ["item 0:r1", "item 1:r2"]);
            await click(page, "append");
            await until(list, ["item 0:r1", "item 1:r2", "item 2:n6"]);
        });

        test("string and object keys match by content and identity, and a render can set a state", async t => {
            const { page } = await open(t, dir);
            const words = prefix(page, "word ");
            const objects = prefix(page, "object ");
            await until(words, ["word 0:x", "word 1:y"]);
            await until(objects, ["object o1", "object o2"]);
            await page.getByText("renders 2").waitFor();
            await click(page, "words");
            await until(words, ["word 0:y", "word 1:z", "word 2:x"]);
            await page.getByText("renders 3").waitFor();
            await click(page, "objects");
            await until(objects, ["object o2", "object o1"]);
        });
    });
});
