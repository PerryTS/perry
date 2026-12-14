// `declare function` imports resolve from the page's `__ffiImports`.
import assert from "node:assert/strict";
import { copyFileSync } from "node:fs";
import { join } from "node:path";
import test from "node:test";

import { compile, eachEngine, program, until, workspace } from "./harness.mjs";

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

const root = workspace();
const bundle = compile(root, program("ffi.ts"));
const calls = compile(root, program("ffi-calls.ts"));
const builtins = compile(root, program("ffi-builtins.ts"));
copyFileSync(program("ffi-metadata-lib.ts"), join(root, "ffi-metadata-lib.ts"));
const metadata = compile(root, program("ffi-metadata.ts"));

const CALLS = `[] [1,2,3]
[1,2] [3]
[4]
false true boom
true true wrong type
false false plain
true web-runtime: __ffiImports.host_missing is not a function
[2,"three"] [1,2,"three",4] []
[5,6] [{"a":1},null,true]
after
`;

function callStubs() {
    const show = (...args) => JSON.stringify(args);
    globalThis.__ffiImports = {
        host_count: show,
        host_over: show,
        host_this: show,
        host_throws: kind => {
            if (kind === "error") throw new Error("boom");
            if (kind === "type") throw new TypeError("wrong type");
            throw "plain";
        },
    };
}

eachEngine(({ open }) => {
    test("a call passes what it writes and its errors are catchable", async t => {
        const { page } = await open(t, calls, { init: callStubs });
        await page.locator('html[data-exit-code="0"]').waitFor({ state: "attached" });
        await until(page.printed, CALLS);
    });

    test("a declared gc is the runtime's, not a host import", async t => {
        const init = () => { globalThis.__ffiImports = { gc: () => { throw new Error("asked the page"); } }; };
        const { page } = await open(t, builtins, { init });
        await page.locator('html[data-exit-code="0"]').waitFor({ state: "attached" });
        await until(page.printed, "function undefined\ncollected\ngc argument\nundefined undefined undefined\n");
    });

    test("a metadata call evaluates its arguments, an import of the same name is called", async t => {
        const { page } = await open(t, metadata);
        await page.locator('html[data-exit-code="0"]').waitFor({ state: "attached" });
        await until(page.printed, "metadata argument\nstring\nown version 42\nown gc ran\n");
    });

    test("declare function calls the page's __ffiImports", async t => {
        const { page } = await open(t, bundle, { init: stubs });
        // The last call has no function on the page, which ends the program.
        await page.locator('html[data-exit-code="1"]').waitFor({ state: "attached" });
        assert.match(page.printed(), /__ffiImports\.bloom_missing is not a function/);
        assert.ok(page.printed().startsWith(EXPECTED), page.printed());
        assert.deepEqual(await page.evaluate(() => window.calls), [
            [800, 600, "a long window title: ñ ✓", true],
            ["0", "1.5", "-2", "100", "1", "0", "0", "NaN"],
            [1, "two", { three: 3 }],
        ]);
    });
});
