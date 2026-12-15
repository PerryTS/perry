// The names of the browser target: `web` is the page, `web-runtime` and `wasm` are old spellings of it,
// `web-legacy` is the previous backend. No browser is involved.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { copyFileSync, existsSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { describe, test } from "node:test";
import { compiler, program, workspace } from "./harness.mjs";

const perry = (root, args) => spawnSync(compiler, ["compile", "run-page.ts", "--no-cache", ...args], {
    cwd: root, encoding: "utf8", timeout: 120000,
});
const files = dir => ["index.html", "perry-host.js", "run-page.wasm"].map(name => readFileSync(join(dir, name)));

describe("browser target names", () => {
    const root = workspace();
    copyFileSync(program("run-page.ts"), join(root, "run-page.ts"));

    test("web and its old spellings write the same page; only the old spellings warn", () => {
        const pages = {};
        for (const name of ["web", "web-runtime", "wasm"]) {
            const run = perry(root, ["--target", name, "-o", "out-" + name]);
            assert.equal(run.status, 0, run.stderr);
            assert.equal(/warning: `(web-runtime|wasm)` is now called `web`/.test(run.stderr), name !== "web", name);
            pages[name] = files(join(root, "out-" + name));
        }
        assert.deepEqual(pages["web-runtime"], pages.web);
        assert.deepEqual(pages.wasm, pages.web);
    });

    test("-o names a directory: a file name is refused before anything is made", () => {
        for (const name of ["x.html", "x.wasm"]) {
            const run = perry(root, ["--target", "web", "-o", name]);
            assert.notEqual(run.status, 0, name);
            assert.match(run.stderr, /-o <directory>/);
            assert.equal(existsSync(join(root, name)), false, `${name} must not exist`);
        }
        const wasm = perry(root, ["--target", "web", "-o", "x.wasm"]).stderr;
        assert.match(wasm, /--target wasip1/);
        assert.match(wasm, /--target web-legacy -o app\.wasm/);
    });

    test("an existing file is never replaced by the page directory", () => {
        const file = join(root, "native-app");
        writeFileSync(file, "native");
        const run = perry(root, ["--target", "web", "-o", "native-app"]);
        assert.notEqual(run.status, 0);
        assert.match(run.stderr, /is a file/);
        assert.equal(readFileSync(file, "utf8"), "native");
    });

    test("--minify has no effect for web, and says so", () => {
        const run = perry(root, ["--target", "web", "--minify", "-o", "out-minify"]);
        assert.equal(run.status, 0, run.stderr);
        assert.match(run.stderr, /warning: --minify has no effect for --target web/);
        assert.deepEqual(files(join(root, "out-minify")), files(join(root, "out-web")));
    });

    test("web-legacy keeps writing the old single page, and warns that it goes away", () => {
        const run = perry(root, ["--target", "web-legacy", "--minify", "-o", "legacy.html"]);
        assert.equal(run.status, 0, run.stderr);
        assert.match(run.stderr, /web-legacy.*goes away in the next release/);
        assert.match(readFileSync(join(root, "legacy.html"), "utf8"), /^<!DOCTYPE html>/i);
        assert.equal(perry(root, ["--target", "web-legacy", "-o", "legacy.wasm"]).status, 0);
        assert.equal(readFileSync(join(root, "legacy.wasm")).subarray(0, 4).toString("latin1"), "\0asm");
    });
});
