// LazyVStack creates a row the first time it can be seen.
import assert from "node:assert/strict";
import { describe, test } from "node:test";
import { compile, eachEngine, program, until, workspace } from "./harness.mjs";

const exact = (page, text) => page.getByText(text, { exact: true });
const button = (page, name) => page.getByRole("button", { name, exact: true });
const rows = (page, name) => page.locator("span").evaluateAll((all, name) => all
    .map(e => e.textContent.match(new RegExp(`^${name} (\\d+)`))?.[1]).filter(Boolean).map(Number), name);

describe("lazy list", () => {
    const dir = compile(workspace(), program("lazy-list.ts"));

    eachEngine(({ open }) => {
        test("creates the rows that can be seen", async t => {
            const { page } = await open(t, dir);
            const last = () => page.printed().trimEnd().split("\n").at(-1);
            const renders = async expected => {
                await button(page, "report").click();
                await until(last, `renders ${expected}`);
            };
            // Five rows fit; ten more are ready past the edge.
            await exact(page, "row 14").waitFor({ state: "attached" });
            await renders(15);

            // A bound state updates the rows in place.
            await button(page, "set").click();
            await exact(page, "tick 1").first().waitFor();
            await renders(15);

            await button(page, "middle").click();
            await exact(page, "row 5000").waitFor();
            const box = await exact(page, "row 5000").boundingBox();
            assert.ok(box.y >= 0 && box.y < 900);
            await button(page, "tap 5001").click();
            await until(last, "tapped 5001");
            await renders(40);
            // Coming back finds the first rows as they were, still in order.
            await button(page, "top").click();
            await button(page, "tap 1").click();
            await until(last, "tapped 1");
            await renders(40);
            const order = await rows(page, "row");
            assert.deepEqual(order, order.toSorted((a, b) => a - b));

            await button(page, "tall").click();
            await until(async () => (await exact(page, "row 1").locator("..").boundingBox())?.height, 110);
            await button(page, "three").click();
            await until(() => rows(page, "row"), [0, 1, 2]);
        });

        test("asks for pages until a short list fills its view", async t => {
            const { page } = await open(t, dir);
            // Five rows fit, and six end one row below them, which still counts as the end.
            await until(() => page.printed().match(/^page .*$/gm), ["page 1 items 6", "page 2 items 10"]);
            await exact(page, "item 9 of 10").waitFor({ state: "attached" });
        });

        test("follows the scroll of a view around it", async t => {
            const { page } = await open(t, dir);
            await exact(page, "nested 0").waitFor();
            assert.ok((await rows(page, "nested")).length < 20);
            await exact(page, "above").evaluate(e => { e.parentElement.parentElement.scrollTop = 44 * 3000; });
            await exact(page, "nested 3000").waitFor();
            assert.ok((await rows(page, "nested")).length < 50);
        });
    });
});
