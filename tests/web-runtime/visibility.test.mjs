// Paired and standalone visibility bindings on the same guest State.
import assert from "node:assert/strict";
import { describe, test } from "node:test";
import { compile, dispose, eachEngine, program, workspace } from "./harness.mjs";

describe("visibility", () => {
    const dir = compile(workspace(), program("visibility.ts"));

    eachEngine(({ open }) => {
        for (const [name, csp] of [["without a CSP", undefined], ["under style-src 'self'", "style-src 'self'"]]) {
            test("toggles, restores flex layout and stops on disposal " + name, async t => {
                const { page } = await open(t, dir, { csp });
                const yes = page.getByText("Yes", { exact: true });
                const no = page.getByText("No", { exact: true });
                const extra = page.getByText("Extra", { exact: true });
                const flip = page.getByRole("button", { name: "Flip" });
                await yes.waitFor({ state: "attached" });
                await extra.waitFor({ state: "attached" });
                await no.waitFor();
                assert.equal(await yes.isVisible(), false);
                assert.equal(await extra.isVisible(), false);
                for (const visible of [true, false, true]) {
                    await flip.click();
                    await (visible ? yes : no).waitFor();
                    assert.equal(await yes.evaluate(el => getComputedStyle(el.parentElement).display),
                        visible ? "flex" : "none");
                    assert.equal(await no.isVisible(), !visible);
                    assert.equal(await extra.isVisible(), visible);
                }
                await dispose(page);
                await flip.click();
                assert.equal(await yes.isVisible(), true);
                assert.equal(await no.isVisible(), false);
                assert.equal(await extra.isVisible(), true);
            });
        }
    });
});
