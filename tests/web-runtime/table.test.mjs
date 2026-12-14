// perry/ui Table as an HTML table, with NSTableView's selection and sort events.
import assert from "node:assert/strict";
import { describe, test } from "node:test";
import { compile, eachEngine, example, program, until, workspace } from "./harness.mjs";

const exact = (page, text) => page.getByText(text, { exact: true });
const button = (page, name) => page.getByRole("button", { name, exact: true });

describe("table", () => {
    const dir = compile(workspace(), program("table.ts"));
    const nested = compile(workspace(), program("table-nested.ts"));
    const documented = compile(workspace(), example("table/snippets.ts"));

    eachEngine(({ open }) => {
        test("renders, selects, sorts and resizes", async t => {
            const { page } = await open(t, dir);
            await exact(page, "cat").waitFor();
            const rows = page.locator("tbody tr");
            const texts = () => page.locator("tbody tr td:first-child").allTextContents();
            const chosen = () => rows.evaluateAll(all => all.map((e, i) => e.getAttribute("aria-selected") === "true" ? i : -1).filter(i => i >= 0));
            const report = async expected => {
                await button(page, "report").click();
                await until(() => page.printed().trimEnd().split("\n").at(-1), expected);
            };

            assert.match(page.printed(), /^initial -1 0 -1\nfilter né\n/);
            assert.deepEqual(await page.locator("thead th").allTextContents(), ["Name", "Action"]);
            assert.equal((await page.locator("thead th").first().boundingBox()).width, 150);

            await exact(page, "bob").click();
            await until(() => page.printed().includes("select 1\n"), true);
            assert.deepEqual(await chosen(), [1]);
            await exact(page, "bob").click();
            // A control inside a cell keeps its click.
            await button(page, "edit 2").click();
            await until(() => page.printed().includes("edit 2\n"), true);
            assert.equal(page.printed().match(/^select /gm).length, 1);
            await report("selected 1 of [1]");

            await page.keyboard.press("Tab");
            await exact(page, "ann").click();
            await page.keyboard.press("ArrowDown");
            await page.keyboard.press("ArrowDown");
            await report("selected 2 of [2]");

            await button(page, "multi").click();
            await exact(page, "ann").click({ modifiers: ["Shift"] });
            await report("selected 0 of [0,1,2]");
            await exact(page, "bob").click({ modifiers: [process.platform === "darwin" ? "Meta" : "Control"] });
            await report("selected 2 of [0,2]");

            await exact(page, "Name").click();
            await exact(page, "Name").click();
            await exact(page, "Action").click();
            await until(() => page.printed().match(/^sort .*$/gm), ["sort 0 1", "sort 0 0", "sort 1 1"]);

            await button(page, "grow").click();
            await exact(page, "dan").waitFor();
            assert.deepEqual(await chosen(), [0, 2]);
            await button(page, "shrink").click();
            await until(texts, ["ann"]);
            await report("selected 0 of [0]");
        });

        test("keeps a nested update and a nested table to themselves", async t => {
            const { page } = await open(t, nested);
            await exact(page, "item 2").waitFor();
            await button(page, "shrink").click();
            await until(() => page.getByText(/^item /).allTextContents(), ["item 0"]);

            await exact(page, "inner 2").click();
            await until(() => page.printed(), "inner 2\n");
            await button(page, "report").click();
            await until(() => page.printed(), "inner 2\nselected -1 2\n");
        });

        test("runs the documented snippets", async t => {
            const { page } = await open(t, documented);
            await page.locator("#perry-root table").waitFor();
            const table = page.locator("#perry-root table");
            assert.deepEqual(await table.locator("thead th").allTextContents(), ["Name", "Email", "Role"]);
            assert.equal(await table.locator("tbody tr").count(), 5);
            await table.getByText("bob@example.com").click();
            await exact(page, "Selected: Bob").waitFor();
        });
    });
});
