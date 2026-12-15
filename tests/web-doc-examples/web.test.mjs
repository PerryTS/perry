// Every documentation example whose banner lists `web` compiles for `--target web`.
// perry-doc-tests reads the same `// targets:` banners; this needs a compiler built with `target-wasi`
// and the wasip1 archive, like tests/web-runtime. `npm run test:web-doc-examples`.
import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join, relative } from "node:path";
import { describe, test } from "node:test";
import { promisify } from "node:util";
import { compiler, repo, workspace } from "../web-runtime/harness.mjs";

const run = promisify(execFile);

/** Examples that cannot link for `web` yet, with the reason. Each must fail, and every other one must compile. */
const cannotLink = {};

function* sources(dir) {
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
        const path = join(dir, entry.name);
        if (entry.isDirectory()) yield* sources(path);
        else if (entry.name.endsWith(".ts")) yield path;
    }
}

/** The `// targets:` list of a file's leading comment block, as perry-doc-tests reads it. */
function targets(path) {
    for (const line of readFileSync(path, "utf8").split("\n")) {
        const banner = /^\/\/ targets: (.*)$/.exec(line);
        if (banner) return banner[1].split(",").map(name => name.trim());
        if (!line.startsWith("//") && line.trim() !== "") return [];
    }
    return [];
}

const examples = [...sources(join(repo, "docs/examples"))]
    .filter(path => targets(path).includes("web"))
    .map(path => relative(repo, path));
// A banner parser that finds nothing would make every example pass by not running.
assert.ok(examples.length > 0, "no documentation example lists the `web` target");
for (const path of Object.keys(cannotLink)) {
    assert.ok(examples.includes(path), `${path} is listed as unable to link but does not list \`web\``);
}

describe("documentation examples for --target web", { concurrency: 4 }, () => {
    const root = workspace();
    examples.forEach((example, index) => {
        test(example, async () => {
            const out = join(root, String(index));
            const compile = run(compiler, ["compile", join(repo, example), "--target", "web", "--no-cache", "-o", out],
                { timeout: 300000, encoding: "utf8" });
            if (example in cannotLink) {
                await assert.rejects(compile, `${example} now compiles; remove it from cannotLink (${cannotLink[example]})`);
                return;
            }
            await compile;
            assert.ok(statSync(join(out, "index.html")).size > 0);
            assert.ok(readdirSync(out).some(name => name.endsWith(".wasm")));
        });
    });
});
