// The documentation examples, compiled unchanged, and their computed styles.
import assert from "node:assert/strict";
import { describe, test } from "node:test";
import { assertStyles, compile, eachEngine, example, program, workspace } from "./harness.mjs";

const examples = {
    async "layout/nesting"(page) {
        const divider = page.getByRole("separator");
        assert.deepEqual(await divider.evaluate(el => [
            el.previousElementSibling.textContent, el.nextElementSibling.textContent,
        ]), ["My AppSettings", "Welcome!Action 1Action 2"]);
        const box = await divider.boundingBox();
        assert.ok(box.width > 0 && box.height > 0);
    },
    async "layout/max-width"(page) {
        const column = page.locator("#perry-root > div > div");
        await assertStyles(column, { padding: "32px", maxWidth: "720px" });
        for (const width of [1000, 480]) {
            await page.setViewportSize({ width, height: 500 });
            const parent = await page.locator("#perry-root > div").boundingBox();
            const box = await column.boundingBox();
            assert.equal(box.width, Math.min(720, parent.width));
            assert.equal(box.x - parent.x, (parent.width - box.width) / 2);
        }
    },
    async "styling/counter_card"(page) {
        const card = page.locator("#perry-root > div");
        await assertStyles(card, { padding: "40px", borderRadius: "16px", backgroundColor: "rgb(255, 255, 255)" });
        await assertStyles(page.getByText("Counter"), { fontSize: "28px", color: "rgb(25, 25, 25)" });
        const plus = page.getByRole("button", { name: "+" });
        await assertStyles(plus, { borderRadius: "20px", backgroundColor: "rgb(52, 198, 88)" });
        await plus.click();
        await assertStyles(page.getByText("1", { exact: true }), {
            fontSize: "48px", fontFamily: "monospaced", color: "rgb(0, 121, 255)",
        });
        await page.getByRole("button", { name: "-" }).click();
        await page.getByText("0", { exact: true }).waitFor();
    },
    async "styling/dynamic_color"(page) {
        const buttons = page.getByRole("button");
        await buttons.last().waitFor();
        assert.deepEqual(await buttons.allTextContents(), ["Primary", "Delete"]);
        async function checkColors() {
            const common = { color: "rgb(255, 255, 255)", padding: "12px", borderRadius: "8px" };
            await assertStyles(buttons.first(), { ...common, backgroundColor: "rgb(59, 130, 246)" });
            await assertStyles(buttons.last(), { ...common, backgroundColor: "rgb(255, 0, 0)" });
        }
        await checkColors();
        await buttons.first().click();
        await buttons.last().click();
        await checkColors();
    },
    async "widgets/text"(page) {
        await assertStyles(page.getByText("Hello, World!"), {
            fontSize: "18px", color: "rgb(51, 51, 51)", fontFamily: "Menlo",
        });
        await assertStyles(page.getByText("Bold"), { fontSize: "20px", fontWeight: "900" });
    },
    async "styling/shadow"(page) {
        await assertStyles(page.getByRole("button"), {
            padding: "16px 24px", borderRadius: "12px", boxShadow: "rgba(0, 0, 0, 0.25) 0px 4px 12px 0px",
        });
    },
    async "styling/style_props"(page) {
        await assertStyles(page.getByRole("button", { name: "Save" }), {
            borderTopWidth: "1px", borderTopStyle: "solid", borderTopColor: "rgba(0, 0, 0, 0.1)", opacity: "0.95",
        });
    },
    async "styling/button_inline_style"(page) {
        const save = page.getByRole("button", { name: "Save" });
        await assertStyles(save, { borderTopWidth: "1px", borderTopColor: "rgba(0, 0, 0, 0.1)", pointerEvents: "auto" });
        assert.equal(await save.getAttribute("title"), "Save the current document");
        assert.equal(await save.isEnabled(), true);
        await save.click();
        await page.locator("#output", { hasText: "saved" }).waitFor({ state: "attached" });
    },
    async "styling/stack_inline_style"(page) {
        const stacks = page.locator("#perry-root > div > div");
        await assertStyles(stacks.first(), {
            padding: "16px", borderRadius: "12px", boxShadow: "rgba(0, 0, 0, 0.1) 0px 2px 8px 0px",
        });
        await assertStyles(stacks.last(), {
            padding: "8px 16px", borderRadius: "6px", backgroundColor: "rgb(51, 51, 51)",
        });
    },
    async disabled(page) {
        const button = page.getByRole("button", { name: "Disabled" });
        await button.waitFor();
        assert.equal(await button.isDisabled(), true);
        await assertStyles(button, { opacity: "0.5", pointerEvents: "none" });
        await button.evaluate(element => element.click());
        await page.getByRole("button", { name: "Report" }).click();
        await page.locator("#output", { hasText: "reported" }).waitFor({ state: "attached" });
        assert.equal((await page.locator("#output").textContent()).trim(), "reported");
    },
};

describe("styled examples", () => {
    const root = workspace();
    const dirs = Object.fromEntries(Object.keys(examples).map(name => [name,
        compile(root, name === "disabled" ? program("disabled.ts") : example(name + ".ts"))]));

    eachEngine(({ open }) => {
        for (const [name, verify] of Object.entries(examples)) {
            test(name, async t => {
                // The counter card also proves styles apply under a strict style CSP.
                const csp = name === "styling/counter_card" ? "style-src 'self'" : undefined;
                const { page } = await open(t, dirs[name], { csp });
                await verify(page);
            });
        }
    });
});
