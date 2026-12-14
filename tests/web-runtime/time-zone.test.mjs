// Under Node the program's local time is the host's, and `TZ` is only what the host set.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { join } from "node:path";
import { test } from "node:test";
import { compile, program, workspace } from "./harness.mjs";

const dir = compile(workspace(), program("time-zone.ts"));

const { TZ: _, ...unset } = process.env;

for (const [name, env] of [["a set TZ", { ...unset, TZ: "Australia/Darwin" }], ["no TZ", unset]]) {
    test(`local time under Node with ${name}`, () => {
        const run = file => execFileSync(process.execPath, [file], { encoding: "utf8", timeout: 30000, env });
        assert.equal(run(join(dir, "perry-host.js")), run(program("time-zone.ts")));
    });
}
