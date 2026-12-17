// The compile warns about each `declare function` the page must provide, and only those.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, writeFileSync } from "node:fs";
import { basename, join } from "node:path";
import test from "node:test";

import { compiler, example, program, workspace } from "./harness.mjs";

const root = workspace();

/** Compiles `source` for web-runtime and returns what the compiler wrote to stderr. */
function stderrOf(source, flags = []) {
    const file = basename(source);
    copyFileSync(source, join(root, file));
    const run = spawnSync(compiler, [...flags, "compile", file, "--target", "web-runtime",
        "-o", basename(file, ".ts") + flags.join(""), "--no-cache"], { cwd: root, timeout: 120000, encoding: "utf8" });
    assert.equal(run.status, 0, run.stderr);
    return run.stderr;
}

const HOST_INC = join(workspace(), "host-inc-src.ts");
writeFileSync(HOST_INC, "// the page provides it\n\ndeclare function hostInc(n: number): number;\nconsole.log(hostInc(1));\n");

test("a declared function the page must provide is named with its line", () => {
    const stderr = stderrOf(HOST_INC);
    assert.match(stderr, /^warning: 'hostInc' is declared with 'declare function' but has no implementation for --target web; it is looked up in globalThis\.__ffiImports at run time and throws a TypeError if the page does not provide it \(host-inc-src\.ts:3\)$/m);
    assert.equal(stderr.match(/declare function/g).length, 1, stderr);
});

test("many names are one warning listing each once", () => {
    const stderr = stderrOf(program("ffi-calls.ts"));
    assert.match(stderr, /^warning: 5 functions are declared with 'declare function'/m);
    for (const [name, line] of [["host_count", 1], ["host_over", 2], ["host_this", 4], ["host_throws", 5], ["host_missing", 6]]) {
        assert.equal(stderr.split("\n").filter(l => l === `  ${name} (ffi-calls.ts:${line})`).length, 1, stderr);
    }
});

test("names the compiler or perry/ui implements are not reported", () => {
    assert.doesNotMatch(stderrOf(program("ffi-builtins.ts")), /warning: .*declare function/);
    assert.doesNotMatch(stderrOf(example("counter.ts")), /warning: .*declare function/);
});

test("--quiet silences it", () => {
    assert.doesNotMatch(stderrOf(HOST_INC, ["--quiet"]), /hostInc/);
});
