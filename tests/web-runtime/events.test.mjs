// `perry/ui` events, keyboard and clipboard, in one program and in the documentation example.
import assert from "node:assert/strict";
import { describe, test } from "node:test";
import { compile, eachEngine, example, program, until, workspace } from "./harness.mjs";

describe("events and clipboard", () => {
    const root = workspace();
    const events = compile(root, program("events.ts"));
    const complete = compile(root, example("events/complete.ts"));

    eachEngine(({ open }) => {
        /** Opens the program and returns a way to read only what an action printed. */
        async function start(t, options) {
            const { page } = await open(t, events, options);
            const button = name => page.getByRole("button", { name, exact: true });
            await button("paste").waitFor();
            let seen = page.printed().length;
            const printed = async expected => {
                await until(() => page.printed().slice(seen), expected);
                seen = page.printed().length;
            };
            return { page, button, printed };
        }

        test("pointer events", async t => {
            const { page, printed } = await start(t);
            const label = page.getByRole("button", { name: "clickable" });
            await label.click();
            await printed("label\n");
            // A clickable label is operable from the keyboard, as a button is.
            await label.press("Enter");
            await printed("label\napp down false 0 0 held=0/0\napp up false 0 held=0\n");

            await page.getByText("hover me").hover();
            await printed("hover=true\n");
            await page.mouse.move(399, 299);
            await printed("hover=false\n");
            await page.getByText("double me").dblclick();
            await printed("double\n");
        });

        test("keyboard", async t => {
            const { page, button, printed } = await start(t);
            await page.keyboard.down("a");
            await printed("app down true 0 0 held=1/0\n");
            await page.keyboard.down("a");
            await printed("app down true 0 1 held=1/0\n");
            await page.keyboard.up("a");
            await printed("app up true 0 held=0\n");

            // Logical focus routes keys to the widget until it is given up.
            await button("route").click();
            await page.keyboard.press("b");
            await printed("label down true\nlabel up true\n");
            await button("unroute").click();
            await page.keyboard.press("F9");
            await printed("app down false 0 0 held=0/0\napp up false 0 held=0\n");

            // A shortcut takes exactly its modifiers. The global hotkey is inert.
            const lines = () => page.printed().split("\n").filter(line => line.startsWith("primary"));
            await page.keyboard.press("ControlOrMeta+k");
            await page.keyboard.press("ControlOrMeta+Shift+K");
            await page.keyboard.press("k");
            await page.keyboard.press("g");
            await until(() => lines().join(), "primary+k,primary+shift+k");
            assert.doesNotMatch(page.printed(), /global/);
        });

        test("text field focus and submit", async t => {
            const { page, button, printed } = await start(t);
            const field = page.getByPlaceholder("field");
            const active = () => field.evaluate(element => document.activeElement === element);
            await button("focus field").click();
            await printed("focused\n");
            assert.ok(await active());
            await field.press("Enter");
            await until(() => String(page.printed().includes("submit\n")), "true");
            await button("blur field").click();
            await page.waitForFunction(() => document.activeElement === document.body);
        });

        test("clipboard", async t => {
            const chromium = t.fullName.includes("chromium");
            const context = chromium ? { permissions: ["clipboard-read", "clipboard-write"] } : {};
            const { page, button, printed } = await start(t, { context });
            await button("copy").click();
            if (chromium) {
                await button("paste").click();
                await printed("paste=copied 🐟\n");
            } else {
                // WebKit reads only from a gesture, which a queued callback has not got:
                // the write is checked by pasting.
                const field = page.getByPlaceholder("field");
                await field.press("ControlOrMeta+v");
                await page.waitForFunction(() => document.querySelector("input").value === "copied 🐟");
            }
        });

        test("documented events example", async t => {
            const { page } = await open(t, complete);
            const exact = text => page.getByText(text, { exact: true });
            await exact("Last event: No events yet").waitFor();
            await page.keyboard.press("ControlOrMeta+r");
            await exact("Last event: Keyboard: Cmd+R").waitFor();
            await page.getByRole("button", { name: "Hover me" }).hover();
            await exact("Last event: Hover fired").waitFor();
            await exact("Double-click me").dblclick();
            await exact("Last event: Double-clicked!").waitFor();
            await page.getByRole("button", { name: "Click me" }).click();
            await exact("Last event: Button clicked").waitFor();
        });
    });
});
