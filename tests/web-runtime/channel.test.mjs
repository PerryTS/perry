// The channel a program asks its host over (`perry_runtime::web_host`).
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { repo } from "./harness.mjs";

const source = readFileSync(join(repo, "crates/perry/src/commands/compile/run_pipeline/page-host.js"), "utf8");
const replyChannel = new Function(source + "\nreturn replyChannel;")();

test("a refused request leaves no earlier reply behind", () => {
    const channel = replyChannel(request => request[0] === 1 ? new Uint8Array([7, 8]) : null);
    assert.equal(channel.write([1]), true);
    assert.equal(channel.read(new Uint8Array(1)), 1);
    assert.equal(channel.write([2]), false);
    assert.equal(channel.read(new Uint8Array(4)), 0);
});
