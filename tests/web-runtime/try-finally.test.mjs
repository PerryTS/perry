// A `try`/`finally` over boolean flags used to crash the compiler on wasm32.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { join } from "node:path";
import { test } from "node:test";
import { compile, program, workspace } from "./harness.mjs";

const dir = compile(workspace(), program("try-finally.ts"));

test("try/finally flags compile and run", () => {
    const run = file => execFileSync(process.execPath, [file], { encoding: "utf8", timeout: 30000 });
    assert.equal(run(join(dir, "perry-host.js")), run(program("try-finally.ts")));
});
