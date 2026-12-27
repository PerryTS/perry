// The layout, widget-tree, style, animation and navigation groups of perry/ui.
import assert from "node:assert/strict";
import { describe, test } from "node:test";
import { assertStyles, compile, eachEngine, example, program, workspace } from "./harness.mjs";

const exact = (page, text) => page.getByText(text, { exact: true });
const button = (page, name) => page.getByRole("button", { name, exact: true });
const inline = (locator, property) => locator.evaluate((element, name) => element.style.getPropertyValue(name), property);
const parentTexts = (page, text) => exact(page, text).evaluate(e => [...e.parentElement.children].map(c => c.textContent));

describe("groups", () => {
    const dir = compile(workspace(), program("groups.ts"));

    eachEngine(({ open }) => {
        test("lays out, mutates, styles, animates and navigates", async t => {
            const { page } = await open(t, dir);
            await exact(page, "a").waitFor();

            // Handle-based State ForEach.
            await button(page, "add row").click();
            await exact(page, "row 1").waitFor();
            assert.deepEqual(await parentTexts(page, "a"), ["a", "row 1"]);

            assert.deepEqual(await parentTexts(page, "one"), ["three", "one", "two"]);
            assert.equal(await exact(page, "gone").count(), 0);
            assert.equal(await exact(page, "never").count(), 0);

            const padded = await page.locator("#perry-root div").evaluateAll(all => all.map(e => e.style.padding).filter(Boolean));
            assert.deepEqual(padded, ["1px 4px 3px 2px", "4px 1px 2px 3px"]);

            await button(page, "push").click();
            await exact(page, "Details").waitFor();
            assert.equal(await exact(page, "Home").count(), 0);
            await button(page, "pop").click();
            await exact(page, "Home").waitFor();
            assert.equal(await exact(page, "Details").count(), 0);

            const lazy = page.getByText(/^lazy \d$/);
            await exact(page, "lazy 1").waitFor();
            assert.deepEqual(await lazy.allTextContents(), ["lazy 0", "lazy 1"]);
            await button(page, "grow").click();
            await exact(page, "lazy 2").waitFor();
            assert.deepEqual(await lazy.allTextContents(), ["lazy 0", "lazy 1", "lazy 2"]);

            const [left, right] = [await exact(page, "left").boundingBox(), await exact(page, "right").boundingBox()];
            assert.ok(left.x + left.width <= right.x, "split children sit side by side");

            const styled = exact(page, "styled");
            await assertStyles(styled, { textAlign: "center", letterSpacing: "3px" });
            assert.equal(await inline(styled, "-webkit-line-clamp"), "2");
            await assertStyles(button(page, "after"), { color: "rgb(255, 0, 0)" });

            const labelled = page.getByTestId("go-label");
            for (const [name, value] of [
                ["role", "link"], ["aria-valuetext", "3 of 5"], ["aria-description", "Opens the page"],
            ]) assert.equal(await labelled.getAttribute(name), value);

            const moved = exact(page, "moved");
            assert.equal(await moved.getAttribute("aria-hidden"), "true");
            await button(page, "move").click();
            await button(page, "move").click();
            await page.waitForFunction(() => {
                const element = [...document.querySelectorAll("span")].find(e => e.textContent === "moved");
                return element.style.transform === "translate(20px, 40px)" && element.style.opacity === "0.5";
            });
            assert.match(await inline(moved, "transition"), /0\.05s/);

            await button(page, "scroll").click();
            await exact(page, "offsets 40,20,30").waitFor();
            await page.locator("[data-perry-toast]", { hasText: "toasted" }).waitFor();
            await page.locator("[aria-live=polite]", { hasText: "spoken" }).waitFor({ state: "attached" });
        });
    });
});

// The documented examples `--target web` builds, as that target renders them.
const examples = {
    async "state/todo_app"(page) {
        const field = page.getByPlaceholder("What needs to be done?");
        for (const todo of ["milk", "eggs"]) {
            await field.fill(todo);
            await button(page, "Add").click();
            await exact(page, todo).waitFor();
        }
        await button(page, "Delete").first().click();
        await exact(page, "1 items").waitFor();
        assert.equal(await exact(page, "milk").count(), 0);
        await exact(page, "eggs").waitFor();
    },
    async toast_and_set_text(page) {
        await button(page, "Increment").click();
        await exact(page, "Count: 1").waitFor();
        await exact(page, "Incremented to 1").waitFor();
    },
    async "animation/fade_in"(page) {
        const label = exact(page, "Hello!");
        await page.waitForFunction(() => document.querySelector("#perry-root span")?.style.opacity === "0");
        await button(page, "Toggle").click();
        await page.waitForFunction(() => document.querySelector("#perry-root span")?.style.opacity === "1");
        assert.equal(await inline(label, "transition"), "opacity 0.3s");
    },
    async "animation/snippets"(page) {
        await page.waitForFunction(() => document.querySelector("#perry-root button")?.style.transform === "translate(100px, 200px)");
        assert.equal(await inline(exact(page, "Fading text"), "opacity"), "1");
    },
    async "layout/snippets"(page) {
        assert.equal(await exact(page, "Row 999").count(), 0);
        assert.equal(await exact(page, "temporary").count(), 0);
        assert.equal(await exact(page, "prepended").count(), 0);
        await assertStyles(exact(page, "Full width banner"), { display: "block" });
        await assertStyles(button(page, "Cancel").nth(1), { flexGrow: "1", flexBasis: "0%" });
        await assertStyles(exact(page, "I stretch"), { flexGrow: "249" });
        const badge = exact(page, "3").first();
        await assertStyles(badge, { position: "absolute", left: "280px", top: "10px" });
    },
    async "styling/snippets"(page) {
        await assertStyles(exact(page, "Styled text"), { fontSize: "24px", fontWeight: "900" });
        assert.equal(await inline(button(page, "Small"), "font-size"), "0.75em");
        assert.equal(await button(page, "Submit").isDisabled(), true);
        await exact(page, "Body text").waitFor();
    },
    // As on the web target, appearance colours and SF Symbols are ignored.
    async "styling/appearance_colors"(page) {
        await exact(page, "Favorite").waitFor();
        assert.equal(await inline(exact(page, "Switch macOS appearance to change this palette"), "color"), "");
    },
};

describe("group examples", () => {
    const root = workspace();
    const dirs = {};
    for (const name of Object.keys(examples)) dirs[name] = compile(root, example(name + ".ts"), { out: name.replace("/", "-") });

    eachEngine(({ open }) => {
        for (const [name, check] of Object.entries(examples)) {
            test(name, async t => check((await open(t, dirs[name])).page));
        }
    });
});
