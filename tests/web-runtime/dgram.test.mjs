// A page has no UDP sockets: a bind fails like Node's, from a later tick, with the
// code `listen` reports there, and the program ends.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { join } from "node:path";
import { test } from "node:test";
import { compile, program, workspace } from "./harness.mjs";

const root = workspace();
const run = name => spawnSync(process.execPath, [join(compile(root, program(name)), "perry-host.js")],
    { encoding: "utf8", timeout: 30000 });

test("bind and send fail with EADDRNOTAVAIL instead of hanging", () => {
    const { status, stdout } = run("dgram-bind.ts");
    assert.equal(status, 0);
    assert.deepEqual(stdout.trim().split("\n").sort(), [
        "bind error EADDRNOTAVAIL bind",
        "bind returned",
        "once rejected EADDRNOTAVAIL bind",
        "send callback EADDRNOTAVAIL bind",
    ]);
});

test("a failed bind without an error listener is an uncaught exception", () => {
    const { status, stdout, stderr } = run("dgram-bind-uncaught.ts");
    assert.equal(stdout, "bind returned\n");
    assert.match(stderr, /bind EADDRNOTAVAIL/);
    assert.equal(status, 1);
});
