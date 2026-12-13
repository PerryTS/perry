// The widgets built in Rust over the DOM primitives, in the documentation examples
// and in one program that checks their layout.
import assert from "node:assert/strict";
import { describe, test } from "node:test";
import { assertStyles, compile, eachEngine, example, program, workspace } from "./harness.mjs";

const exact = (page, text) => page.getByText(text, { exact: true });

const examples = {
    async "widgets/picker"(page) {
        const select = page.locator("select");
        await select.locator("option").nth(2).waitFor({ state: "attached" });
        assert.deepEqual(await select.locator("option").allTextContents(), ["Option A", "Option B", "Option C"]);
        await select.selectOption({ index: 2 });
        await exact(page, "Selected index: 2").waitFor();
    },
    async "widgets/secure_field"(page) {
        const input = page.getByPlaceholder("Enter password...");
        await input.fill("hunter2");
        assert.equal(await input.getAttribute("type"), "password");
    },
    async "widgets/textarea"(page) {
        const area = page.getByPlaceholder("Enter multi-line text...");
        await area.fill("one\ntwo 🐟");
        assert.equal(await area.inputValue(), "one\ntwo 🐟");
    },
    async "widgets/progressview"(page) {
        await page.locator("progress").waitFor();
        assert.equal(await page.locator("progress").getAttribute("value"), null);
    },
    async "widgets/sections"(page) {
        await page.locator("legend").nth(1).waitFor();
        assert.deepEqual(await page.locator("legend").allTextContents(), ["Personal Info", "Settings"]);
        assert.equal(await page.locator("fieldset").first().locator("input[type=text]").count(), 1);
        assert.equal(await page.locator("fieldset").last().locator("input[type=checkbox]").count(), 1);
    },
    async "widgets/image_symbol"(page) {
        const icons = page.locator("span[aria-hidden]");
        await icons.nth(2).waitFor({ state: "attached" });
        await assertStyles(icons.first(), { width: "32px", height: "32px" });
        assert.match(await icons.first().getAttribute("style"), /symbols\/star\.fill\.svg/);
    },
    async swap(page) {
        const button = name => page.getByRole("button", { name });
        await button("swap").click();
        await exact(page, "other").waitFor();
        // A state write reaches the detached field.
        await button("write").click();
        await button("restore").click();
        await button("press").click();
        await exact(page, "count=1").waitFor();
        const field = page.getByPlaceholder("draft");
        assert.equal(await field.inputValue(), "written while away");
        await field.fill("typed");
        await button("swap").click();
        await button("restore").click();
        assert.equal(await field.inputValue(), "typed");
    },
    async widgets(page) {
        // A ZStack's children share one cell, the last one on top.
        const front = exact(page, "front");
        await front.waitFor();
        const box = await front.boundingBox();
        assert.deepEqual(await exact(page, "back").boundingBox(), box);
        assert.equal(await page.evaluate(([x, y]) => document.elementFromPoint(x, y).textContent,
            [box.x + 2, box.y + 2]), "front");
        // A fixed size holds and replaces an earlier max-width cap and its centring.
        const sized = exact(page, "sized").locator("..");
        const fixed = await sized.boundingBox();
        const stack = await sized.locator("..").boundingBox();
        assert.deepEqual([fixed.x - stack.x, fixed.width, fixed.height], [0, 300, 80]);
        await assertStyles(sized, {
            backgroundColor: "rgb(0, 255, 0)",
            backgroundImage: "linear-gradient(rgb(255, 0, 0), rgb(0, 0, 255))",
        });
        // A new scroll child replaces the old one and scrolls.
        assert.equal(await exact(page, "old").count(), 0);
        const [content, view] = await exact(page, "row 0").locator("../..")
            .evaluate(el => [el.scrollHeight, el.clientHeight]);
        assert.ok(view === 60 && content > view, `${content} in ${view}`);
        // stateBindTextfield reaches a TextArea and a SecureField, both ways.
        await page.getByRole("button", { name: "fill" }).click();
        await exact(page, "notes=set by code").waitFor();
        assert.equal(await page.getByPlaceholder("notes").inputValue(), "set by code");
        await page.getByPlaceholder("secret").fill("typed");
        await exact(page, "secret=typed").waitFor();
    },
};

describe("Rust widgets", () => {
    const root = workspace();
    const dirs = Object.fromEntries(Object.keys(examples).map(name => [name,
        compile(root, ["swap", "widgets"].includes(name) ? program(name + ".ts") : example(name + ".ts"))]));

    eachEngine(({ open }) => {
        for (const [name, verify] of Object.entries(examples)) {
            test(name, async t => {
                // The layout program also proves layering works under a strict style CSP.
                const csp = name === "widgets" ? "style-src 'self'" : undefined;
                const { page } = await open(t, dirs[name], { csp });
                await verify(page);
            });
        }
    });
});
