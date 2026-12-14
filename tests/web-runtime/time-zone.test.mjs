// Under Node the program's local time is the host's, not UTC.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { join } from "node:path";
import { test } from "node:test";
import { compile, program, workspace } from "./harness.mjs";

const dir = compile(workspace(), program("time-zone.ts"));

test("local time follows Node's time zone", () => {
    const env = { ...process.env, TZ: "Australia/Darwin" };
    const run = file => execFileSync(process.execPath, [file], { encoding: "utf8", timeout: 30000, env });
    assert.equal(run(join(dir, "perry-host.js")), run(program("time-zone.ts")));
});
