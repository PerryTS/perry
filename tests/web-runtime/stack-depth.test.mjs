// The engine stack bounds recursion: callbacks must not spend it on runtime frames.
import test from "node:test";

import { compile, eachEngine, program, until, workspace } from "./harness.mjs";

const bundle = compile(workspace(), program("stack-depth.ts"));

eachEngine(({ open }) => {
    test("recursion through array callbacks reaches Node's depth, then throws RangeError", async t => {
        const { page } = await open(t, bundle);
        await page.locator('html[data-exit-code="1"]').waitFor({ state: "attached" });
        await until(async () => /^2000 2000 2000\nRangeError: /.test(await page.printed()), true);
    });
});
