// The documented counter against the real guest, not a JS State substitute.
import assert from "node:assert/strict";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { describe, test } from "node:test";
import { compile, dispose, eachEngine, example, workspace } from "./harness.mjs";

// Holds back the guest's button until the test has removed an unrelated node.
function delayButton() {
    const instantiate = WebAssembly.instantiate;
    WebAssembly.instantiate = (module, imports) => {
        const env = imports.env;
        const create = env.perry_dom_create;
        const add = env.perry_ui_widget_add_child;
        let pending;
        env.perry_dom_create = (node, ...args) => {
            pending = BigInt(node);
            create(node, ...args);
        };
        env.perry_ui_widget_add_child = (parent, child) => {
            if (child !== pending) return add(parent, child);
            window.mountButton = () => add(parent, child);
        };
        return instantiate(module, imports);
    };
}

describe("counter", () => {
    const dir = compile(workspace(), example("counter.ts"));

    eachEngine(({ open }) => {
        test("counts through guest callbacks and stops on disposal", async t => {
            const { page } = await open(t, dir, { init: delayButton });
            const label = page.locator("#perry-root span");
            await label.waitFor();
            await page.evaluate(async () => {
                document.body.appendChild(document.createElement("div")).remove();
                await new Promise(resolve => setTimeout(resolve, 0));
                window.mountButton();
            });
            assert.equal(await page.locator("#perry-root button").count(), 1);
            assert.equal(await page.title(), "Counter");
            assert.equal(await label.innerText(), "Count: 0");
            const button = page.getByRole("button", { name: "Increment" });
            for (let n = 1; n <= 3; n++) {
                await button.click();
                await page.getByText("Count: " + n, { exact: true }).waitFor();
            }
            await button.evaluate(element => {
                for (let i = 0; i < 27; i++) element.click();
            });
            await page.getByText("Count: 30", { exact: true }).waitFor();
            await dispose(page);
            await button.click();
            assert.equal(await label.innerText(), "Count: 30");
        });
    });
});

test("the DOM session is emitted only for programs with a UI", () => {
    const root = workspace();
    const source = join(root, "app.ts");
    const host = () => readFileSync(join(root, "dist", "perry-host.js"), "utf8");
    const build = text => {
        writeFileSync(source, text);
        compile(root, source, { out: "dist" });
        return host();
    };
    const counter = readFileSync(example("counter.ts"), "utf8");
    const ui = build(counter);
    assert.match(ui, /function createPerryDomSession/);
    assert.doesNotMatch(build('console.log("plain");\n'), /function createPerryDomSession/);
    assert.equal(build(counter), ui);
});
