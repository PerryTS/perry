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
const pageObjects = compile(root, program("ffi-page-objects.ts"));
const pageRelease = compile(root, program("ffi-page-release.ts"));
const pageMembers = compile(root, program("ffi-page-members.ts"));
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

const PAGE_OBJECTS = `[object Object] [object Object] [object Object] a date
bare true
{"x":7} undefined
{"a":1,"h":{"x":7}} [{"x":7},null]
{
  "inner": {
    "x": 7
  }
}
{"h":{"x":8}}
{"h":{"x":7}}
{"nested":[{"x":7}]}
circular true
circular true
top level
string resolved true
true true 3
type true wrong type
plain false plain
bigint true web-runtime: a declare function cannot return a bigint
done
`;

function pageObjectStubs() {
    const object = { x: 7 }, circular = {};
    circular.self = circular;
    globalThis.__ffiImports = {
        host_object: () => object,
        host_function: () => () => {},
        host_date: () => ({ toString: () => "a date" }),
        host_circular: () => circular,
        host_bare: () => Object.create(null),
        host_show: value => JSON.stringify(value),
        host_later: (value, ms) => new Promise(resolve => setTimeout(() => resolve(value), ms)),
        host_rejects: async kind => {
            if (kind === "type") throw new TypeError("wrong type");
            if (kind === "bigint") return 1n;
            throw "plain";
        },
    };
}

function releaseStubs() {
    const events = [];
    window.fire = count => {
        for (let i = 0; i < count; i++) {
            const event = { at: i };
            window.first ??= event;
            events.push(new WeakRef(event));
            window.listener(event);
        }
    };
    window.alive = () => events.filter(event => event.deref()).length;
    globalThis.__ffiImports = {
        host_listen: fn => { window.listener = fn; },
        host_is_first: event => event === window.first,
    };
}

// Node's output for the same program with these functions as globals.
const PAGE_MEMBERS = `page page 3 20 3 undefined
true false object function object
page greets x page greets y page greets z
page greets w
20,40,60 hi!!
7 true true [object Object] {"depth":3}
true broken
true
2 3 5
60 10 2 10+20+30
a 1
b 2
true page
`;

function pageMemberStubs() {
    globalThis.__ffiImports = {
        host_object: () => {
            const o = {
                name: "page", inner: { depth: 3 }, items: [10, 20, 30],
                greet(who) { return this.name + " greets " + who; },
                each(fn) { return this.items.map(fn); },
                twice(fn, s) { return fn(fn(s)); },
                fail(message) { throw new RangeError(message); },
            };
            o.self = o;
            return o;
        },
        host_class: () => class Point {
            constructor(x, y) { this.x = x; this.y = y; }
            sum() { return this.x + this.y; }
        },
        host_map: () => new Map([["a", 1], ["b", 2]]),
    };
}

eachEngine(({ open }) => {
    test("a page object the program dropped is released, one it kept stays the same", async t => {
        const { page } = await open(t, pageRelease, { init: releaseStubs });
        await page.waitForFunction(() => window.listener);
        for (let i = 0; i < 20; i++) await page.evaluate(() => window.fire(10000));
        await page.evaluate(() => window.listener(window.first));
        await until(page.printed, "the first again after 200000 true\n");
        // Only Chromium lets a test collect the page's garbage on demand.
        if (page.context().browser().browserType().name() !== "chromium") return;
        const session = await page.context().newCDPSession(page);
        await session.send("HeapProfiler.collectGarbage");
        const alive = await page.evaluate(() => window.alive());
        assert.ok(alive >= 1 && alive < 100000, `${alive} of 200000 alive`);
    });

    test("a page object is read, called, constructed and iterated on the page", async t => {
        const { page } = await open(t, pageMembers, { init: pageMemberStubs });
        await page.locator('html[data-exit-code="0"]').waitFor({ state: "attached" });
        assert.equal(page.printed(), PAGE_MEMBERS);
    });

    test("a page object converts to text and JSON, and a page promise is awaited", async t => {
        const { page } = await open(t, pageObjects, { init: pageObjectStubs });
        await page.locator('html[data-exit-code="0"]').waitFor({ state: "attached" });
        assert.equal(page.printed(), PAGE_OBJECTS);
    });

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
