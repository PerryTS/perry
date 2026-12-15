// The channel a program asks its host over (`perry_runtime::web_host`).
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { repo } from "./harness.mjs";

const source = readFileSync(join(repo, "crates/perry/src/commands/compile/run_pipeline/page-host.js"), "utf8");
const { replyChannel, createFetch, concat, string, u32 } =
    new Function(source + "\nreturn { replyChannel, createFetch, concat, string, u32 };")();

test("a refused request leaves no earlier reply behind", () => {
    const channel = replyChannel(request => request[0] === 1 ? new Uint8Array([7, 8]) : null);
    assert.equal(channel.write([1]), true);
    assert.equal(channel.read(new Uint8Array(1)), 1);
    assert.equal(channel.write([2]), false);
    assert.equal(channel.read(new Uint8Array(4)), 0);
});

const request = concat([u32(1), ...string("GET"), ...string("http://host/"), ...string("follow"),
    u32(0), new Uint8Array([0])]);

async function withFetch(replacement, body) {
    const original = globalThis.fetch;
    globalThis.fetch = replacement;
    try {
        await body();
    } finally {
        globalThis.fetch = original;
    }
}

test("a wait that gave up on the host's next event is no longer woken by it", async () => {
    await withFetch(async () => new Response("ok"), async () => {
        const fetching = createFetch(() => true);
        const gone = fetching.arrival();
        gone.cancel();
        const kept = fetching.arrival();
        fetching.operations[6](request);
        await kept.promise;
        const woken = await Promise.race([gone.promise.then(() => true), new Promise(resolve => setTimeout(resolve, 20, false))]);
        assert.equal(woken, false);
    });
});

test("disposing the fetch host aborts what is still outstanding", async () => {
    let signal;
    await withFetch((_, options) => { signal = options.signal; return new Promise(() => {}); }, async () => {
        const fetching = createFetch(() => true);
        fetching.operations[6](request);
        assert.equal(fetching.pending(), true);
        fetching.dispose();
        assert.equal(signal.aborted, true);
        assert.equal(fetching.pending(), false);
    });
});
