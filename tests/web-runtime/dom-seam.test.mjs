// The DOM import seam alone, with a hand-written guest: no compiler needed.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { assertStyles, eachEngine, repo } from "./harness.mjs";

const source = path => readFileSync(join(repo, "crates", path), "utf8");

eachEngine(({ newPage }) => {
    async function seam(t) {
        const page = await newPage(t, { offline: true });
        await page.addScriptTag({ content: [
            source("perry/src/commands/compile/run_pipeline/ui_dom.js"),
            source("perry/src/commands/compile/run_pipeline/web-dom.js"),
        ].join("\n") });
        return page;
    }

    test("handles, strings, styles and callbacks survive guest memory growth", async t => {
        const page = await seam(t);
        await page.evaluate(() => {
            const memory = new WebAssembly.Memory({ initial: 1 });
            // StringHeader.byte_len is a byte count, not the JS string length.
            function put(address, text) {
                const bytes = new TextEncoder().encode(text);
                new DataView(memory.buffer).setUint32(address + 4, bytes.length, true);
                new Uint8Array(memory.buffer, address + 20).set(bytes);
                return BigInt(address);
            }
            // Rust passes UTF-8 slices and allocates its node IDs from 2^30.
            function slice(address, text) {
                const bytes = new TextEncoder().encode(text);
                new Uint8Array(memory.buffer, address, bytes.length).set(bytes);
                return [address, bytes.length];
            }
            const ui = createWebDomImports({
                getMemory: () => memory,
                resolveCallback(handle) {
                    if (handle !== 17) throw new Error("Expected an opaque i32 callback ID");
                    return () => {
                        memory.grow(1);
                        ui.perry_ui_text_set_string(label, put(65536, "Count: 1"));
                    };
                },
                onRun() { document.body.dataset.running = "yes"; },
            });
            const label = ui.perry_ui_text_create(put(64, "Count: 0"));
            ui.perry_ui_text_set_font_weight(label, 22, 0.4);
            ui.perry_ui_text_set_font_family(label, put(256, "Ménlo"));
            ui.perry_ui_text_set_color(label, 1, 0.5, 0, 0.5);
            ui.perry_ui_widget_set_edge_insets(label, 1, 2, 3, 4);
            const node = 2 ** 30;
            ui.perry_dom_create(node, ...slice(128, "button"));
            ui.perry_dom_set_text(node, ...slice(136, "Increment"));
            ui.perry_dom_listen(node, 0, 17);
            const stack = ui.perry_ui_vstack_create(16);
            ui.perry_ui_widget_add_child(stack, label);
            ui.perry_ui_widget_add_child(stack, BigInt(node));
            const app = ui.perry_ui_app_create(put(192, "Counter 🐟"), 400, 300);
            ui.perry_ui_app_set_body(app, stack);
            ui.perry_ui_app_run(app);
            if (![app, stack, label].every(h => typeof h === "bigint" && h > 0n)) {
                throw new Error("Expected i64 widget handles");
            }
        });
        assert.equal(await page.title(), "Counter 🐟");
        assert.equal(await page.locator("body").getAttribute("data-running"), "yes");
        const stack = page.locator("#perry-root > div");
        await assertStyles(stack, { flexDirection: "column", gap: "16px" });
        const label = stack.locator("span");
        assert.equal(await label.innerText(), "Count: 0");
        await stack.getByRole("button", { name: "Increment" }).click();
        assert.equal(await label.innerText(), "Count: 1");
        await assertStyles(label, {
            fontSize: "22px", fontWeight: "700", fontFamily: "Ménlo",
            color: "rgba(255, 127, 0, 0.5)", padding: "1px 4px 3px 2px",
        });
    });

    test("widgets made by Rust and by the host never share a handle", async t => {
        const page = await seam(t);
        const kept = await page.evaluate(() => {
            const memory = new WebAssembly.Memory({ initial: 1 });
            new Uint8Array(memory.buffer, 16, 6).set(new TextEncoder().encode("button"));
            const ui = createWebDomImports({ getMemory: () => memory, resolveCallback() {}, onRun() {} });
            // Rust's first node, then more host widgets than lie below it.
            ui.perry_dom_create(2 ** 16, 16, 6);
            for (let i = 0; i < 2 ** 16 + 4; i++) ui.perry_ui_divider_create();
            return uiHandles.get(2 ** 16).tagName;
        });
        assert.equal(kept, "BUTTON");
    });

    test("a closed alert releases the handles inside it", async t => {
        const page = await seam(t);
        const left = await page.evaluate(() => {
            const memory = new WebAssembly.Memory({ initial: 1 });
            const ui = createWebDomImports({ getMemory: () => memory });
            const before = uiHandles.size;
            const dialog = 2 ** 30;
            ["dialog", "div", "button"].forEach((tag, depth) => {
                const bytes = new TextEncoder().encode(tag);
                new Uint8Array(memory.buffer).set(bytes);
                ui.perry_dom_create(dialog + depth, 0, bytes.length);
                if (depth) ui.perry_ui_widget_add_child(BigInt(dialog + depth - 1), BigInt(dialog + depth));
            });
            ui.perry_dom_modal(dialog, 2);
            return uiHandles.size - before;
        });
        assert.equal(left, 0);
    });

    test("a null callback ID fails before any element exists", async t => {
        const page = await seam(t);
        const failures = await page.evaluate(session => {
            const { env } = new Function("getGuest", session)(() => null);
            const before = uiHandles.size;
            const messages = [
                () => env.perry_dom_listen(2 ** 30, 0, 0),
                () => env.perry_web_toggle_create(0n, 0),
                () => env.perry_web_slider_create(0, 1, 0),
            ].map(create => { try { create(); } catch (error) { return error.message; } });
            return { messages, created: uiHandles.size - before };
        }, source("perry/src/commands/compile/run_pipeline/dom-session.js"));
        assert.deepEqual(failures, {
            messages: ["Button", "Toggle", "Slider"].map(kind => `Cannot retain ${kind} callback`),
            created: 0,
        });
    });
});
