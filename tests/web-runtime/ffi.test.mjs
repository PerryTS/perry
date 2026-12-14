// `declare function` imports resolve from the page's `__ffiImports`.
import assert from "node:assert/strict";
import test from "node:test";

import { compile, eachEngine, program, workspace } from "./harness.mjs";

const EXPECTED = `number true 1
number true 2.5
number true 0
string true 
string true ab
string true a longer string ✓
boolean true true
boolean true false
object true null
undefined true undefined
object played beep
`;

function stubs() {
    const calls = window.calls = [];
    globalThis.__ffiImports = {
        bloom_init_window: (...args) => calls.push(args),
        bloom_draw_rect: (...args) => calls.push(args.map(String)),
        bloom_echo: value => (Array.isArray(value) && calls.push(value), value),
        bloom_make_sound: () => new (class Sound { name = "beep"; })(),
        bloom_play: sound => "played " + sound.name,
    };
}

const bundle = compile(workspace(), program("ffi.ts"));

eachEngine(({ open }) => {
    test("declare function calls the page's __ffiImports", async t => {
        const { page } = await open(t, bundle, { init: stubs });
        // The last call has no function on the page, which ends the program.
        await page.locator('html[data-exit-code="1"]').waitFor({ state: "attached" });
        assert.match(await page.locator("#output").textContent(), /__ffiImports\.bloom_missing is not a function/);
        assert.ok(page.printed().startsWith(EXPECTED), page.printed());
        assert.deepEqual(await page.evaluate(() => window.calls), [
            [800, 600, "a long window title: ñ ✓", true],
            ["0", "1.5", "-2", "100", "1", "0", "0", "NaN"],
            [1, "two", { three: 3 }],
        ]);
    });
});
