// `perry/ui` menus, toolbars, windows, dialogs, app lifecycle and router.
import assert from "node:assert/strict";
import { mkdirSync, writeFileSync } from "node:fs";
import { describe, test } from "node:test";
import { join } from "node:path";
import { compile, dispose, eachEngine, example, program, until, workspace } from "./harness.mjs";

// A clipboard that answers as the system's does: every engine refuses a read without a gesture.
const systemClipboard = () => {
    let text = "";
    const clipboard = { writeText: async value => { text = value; }, readText: async () => text };
    Object.defineProperty(navigator, "clipboard", { value: clipboard });
    navigator.permissions.query = async () => ({ state: "granted" });
};

describe("menus, windows, dialogs, lifecycle and router", () => {
    const root = workspace();
    const chrome = compile(root, program("chrome.ts"));
    const examples = [
        ["dialogs/snippets.ts", "status: ready"],
        ["dialogs/text_editor.ts", "No file open"],
        ["menus/snippets.ts", "Right-click me"],
        ["multi_window/snippets.ts", "Search..."],
        ["overview/frame-persistence.ts", "Move or resize this window, close it, and launch again."],
        ["overview/snippets.ts", "compile-only run"],
        ["tray/snippets.ts", "status"],
        ["events/snippets.ts", "Clickable text"],
    ].map(([name, text]) => [name, text, compile(root, example(name), { out: name.replaceAll("/", "_").slice(0, -3) })]);

    eachEngine(({ open }) => {
        async function start(t, options) {
            const { page } = await open(t, chrome, options);
            const button = name => page.getByRole("button", { name, exact: true });
            await button("fill").waitFor();
            let seen = page.printed().length;
            const printed = async expected => {
                await until(() => page.printed().slice(seen), expected);
                seen = page.printed().length;
            };
            await until(() => String(page.printed().includes("ticked\n")), "true");
            assert.match(page.printed(), /^activate$/m);
            seen = page.printed().length;
            return { page, button, printed, exact: text => page.getByText(text, { exact: true }) };
        }

        test("menu bar, context menu and toolbar", async t => {
            const { page, button, printed, exact } = await start(t);
            assert.equal(await exact("Save").isVisible(), false);
            await button("File").click();
            await button("Save").click();
            await printed("menu save\n");
            await exact("Save").waitFor({ state: "hidden" });
            assert.equal(await exact("stale").count(), 0);

            await button("File").click();
            await page.getByRole("button", { name: "More" }).click();
            await button("Deep").click();
            await printed("menu deep\n");
            await exact("Deep").waitFor({ state: "hidden" });

            // Neither cleared item, nor the one in the cleared submenu, answers its shortcut.
            await page.keyboard.press("ControlOrMeta+k");
            await page.keyboard.press("ControlOrMeta+s");
            await printed("menu save\n");

            await exact("context target").click({ button: "right" });
            await button("Copy").click();
            await printed("context copy\n");

            await button("Run").click();
            await printed("tool run\n");
            assert.equal(await exact("Twice").count(), 0);
        });

        test("window", async t => {
            const { page, button, printed, exact } = await start(t);
            assert.equal(await exact("window body").isVisible(), false);
            await button("show").click();
            await exact("window body").waitFor();
            await button("Inner").click();
            await printed("tool inner\n");
            assert.equal(await exact("Replaced").count(), 0);
            await button("read").click();
            await printed("focus lost\nfield=\n");
            await button("hide").click();
            await exact("window body").waitFor({ state: "hidden" });
        });

        test("sheet and alerts", async t => {
            const { button, printed, exact } = await start(t);
            await button("sheet").click();
            await exact("sheet body").waitFor();
            await button("dismiss").click();
            await exact("sheet body").waitFor({ state: "hidden" });

            await button("alert").click();
            await exact("Message").waitFor();
            await button("OK").click();
            await exact("Message").waitFor({ state: "detached" });

            await button("confirm").click();
            await exact("No undo").waitFor();
            await button("Delete").click();
            await printed("choice=1\n");
            await exact("No undo").waitFor({ state: "detached" });
        });

        test("file dialogs", async t => {
            const { page, button, printed } = await start(t);
            const folder = join(root, "picked");
            mkdirSync(folder, { recursive: true });
            writeFileSync(join(folder, "a.txt"), "hi");
            const file = { name: "a.txt", mimeType: "text/plain", buffer: Buffer.from("hi") };
            let chooser = page.waitForEvent("filechooser");
            await button("open").click();
            await (await chooser).setFiles(file);
            await printed("open=[a.txt]\n");

            chooser = page.waitForEvent("filechooser");
            await button("data").click();
            await (await chooser).setFiles(file);
            await printed("data=[a.txt|data:text/plain;base64,aGk=]\n");

            chooser = page.waitForEvent("filechooser");
            await button("folder").click();
            await (await chooser).setFiles(folder);
            await printed("folder=[picked]\n");

            page.once("dialog", dialog => {
                assert.equal(dialog.defaultValue(), "untitled.txt");
                dialog.accept("b.txt");
            });
            await button("save").click();
            await printed("save=[b.txt]\n");
            page.once("dialog", dialog => dialog.dismiss());
            await button("save").click();
            await printed("save=[]\n");
        });

        test("text field value, router and lifecycle", async t => {
            const { page, button, printed, exact } = await start(t);
            await button("fill").click();
            await button("read").click();
            await printed("field=filled\n");

            await button("navigate").click();
            await printed("route=/next?q=1\n");
            await page.getByRole("link", { name: "about" }).click();
            await printed("route=/about\n");
            await button("path").click();
            await printed("path=/about\n");
            await page.goBack();
            await printed("route=/next?q=1\n");
            assert.ok(await exact("context target").isVisible(), "no reload");

            await page.evaluate(() => document.dispatchEvent(new Event("visibilitychange")));
            await printed("activate\n");
            await dispose(page);
            await until(() => String(page.printed().endsWith("terminate\n")), "true");
        });

        test("a refused clipboard read is undefined", async t => {
            const init = () => Object.defineProperty(navigator, "clipboard", {
                value: { writeText: async () => {}, readText: async () => { throw new Error("refused"); } },
            });
            const { button, printed } = await start(t, { init });
            await button("copy").click();
            await button("paste").click();
            await printed("pasted=undefined\n");
        });

        test("onTerminate runs after a callback suspended at pagehide", async t => {
            const init = () => Object.defineProperty(navigator, "clipboard", {
                value: { readText: () => new Promise(resolve => { window.answer = resolve; }) },
            });
            const { page, button } = await start(t, { init });
            await button("paste").click();
            await page.waitForFunction(() => window.answer);
            await page.evaluate(() => {
                dispatchEvent(new PageTransitionEvent("pagehide", { persisted: false }));
                window.answer("late");
            });
            await page.locator('html[data-exit-code="0"]').waitFor({ state: "attached" });
            await until(() => String(page.printed().endsWith("pasted=late\nterminate\n")), "true");
        });

        for (const [name, text, bundle] of examples) {
            test(`documented example ${name}`, async t => {
                const { page } = await open(t, bundle);
                await page.getByText(text, { exact: true }).first().waitFor();
            });
        }

        test("documented events clipboard", async t => {
            const { page } = await open(t, examples[7][2], { init: systemClipboard });
            await page.getByText("Last event: clipboard length: 17", { exact: true }).waitFor();
        });

        test("documented menus behave", async t => {
            const { page } = await open(t, examples[2][2]);
            const exact = text => page.getByText(text, { exact: true });
            await page.getByRole("button", { name: "File", exact: true }).click();
            await page.getByRole("button", { name: "New", exact: true }).click();
            await exact("status: file/new").waitFor();
            await exact("Right-click me").click({ button: "right" });
            await page.getByRole("button", { name: "Delete", exact: true }).click();
            await exact("status: ctx/delete").waitFor();
        });
    });
});
