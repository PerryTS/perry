// TextField typing and two-way binding against the guest.
import assert from "node:assert/strict";
import { describe, test } from "node:test";
import { compile, dispose, eachEngine, program, workspace } from "./harness.mjs";

// Stands in for a guest with no memory left for an edit over 64 bytes.
function refuseLongInput() {
    const instantiate = WebAssembly.instantiate;
    WebAssembly.instantiate = async (...args) => {
        const { exports } = await instantiate(...args);
        const reserve = length => length > 64 ? 0 : exports.perry_web_input_reserve(length);
        return { exports: { ...exports, perry_web_input_reserve: reserve } };
    };
}

describe("TextField", () => {
    const dir = compile(workspace(), program("textfield.ts"));

    eachEngine(({ open }) => {
        test("keeps typing order, applies bound State and stops on disposal", async t => {
            const { page } = await open(t, dir);
            const input = page.getByPlaceholder("Name");
            const log = page.locator("#output");
            const logged = expected => page.waitForFunction(
                want => document.querySelector("#output").textContent === want, expected);
            const value = expected => page.waitForFunction(
                want => document.querySelector("input").value === want, expected);
            await input.waitFor();
            await value("start");

            // A burst queued in one browser turn keeps its order and the newest text.
            await input.evaluate(element => {
                for (const next of ["a", "ab", "héllo \u{1F980}"]) {
                    element.value = next;
                    element.dispatchEvent(new Event("input"));
                }
            });
            let expected = "typed a\ntyped ab\ntyped héllo \u{1F980}\n";
            await logged(expected);
            await value("héllo \u{1F980}");

            await input.fill("up");
            await value("UP");
            await page.getByRole("button").click();
            await value("sét 🦀");
            expected += "typed up\nstate UP\n";
            await logged(expected);

            const handle = await input.elementHandle();
            await dispose(page);
            await handle.evaluate(element => element.dispatchEvent(new Event("input")));
            assert.equal(await log.textContent(), expected);
        });

        test("restores the field when an edit cannot reach the guest", async t => {
            const { page } = await open(t, dir, { init: refuseLongInput });
            const errors = [];
            page.on("console", message => message.type() === "error" && errors.push(message.text()));
            const input = page.getByPlaceholder("Name");
            const logged = expected => page.waitForFunction(
                want => document.querySelector("#output").textContent === want, expected);
            const value = expected => page.waitForFunction(
                want => document.querySelector("input").value === want, expected);
            const long = "x".repeat(65);
            await input.waitFor();
            await value("start");

            // Back to what the guest wrote, then back to the last accepted edit.
            await input.fill(long);
            await value("start");
            await input.fill("a");
            await logged("typed a\n");
            await input.fill(long);
            await value("a");

            // The app keeps running, and the dropped edits never reached the callback.
            await input.fill("b");
            await logged("typed a\ntyped b\n");
            assert.deepEqual(errors, ["Dropped a 65-byte UI text input", "Dropped a 65-byte UI text input"]);
        });
    });
});
