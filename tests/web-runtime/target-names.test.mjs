// The names of the browser target: `web` is the page, `web-runtime` and `wasm` are old spellings of it,
// `web-legacy` is the previous backend, and `--wasi-preview` picks the preview of `--target wasi`.
// No browser is involved.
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
        assert.match(wasm, /--target wasi --wasi-preview 1/);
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

describe("WASI target names", () => {
    const root = workspace();
    copyFileSync(program("run-page.ts"), join(root, "run-page.ts"));
    const wasm = args => {
        const name = "out-" + args.join("").replace(/[^a-z0-9]/g, "") + ".wasm";
        const run = perry(root, [...args, "-o", name]);
        return { run, bytes: run.status === 0 ? readFileSync(join(root, name)) : null };
    };
    const alias = /warning: `--target wasip1` is now `--target wasi --wasi-preview 1`/g;

    test("wasi --wasi-preview 1, the preview 1 triple and the wasip1 alias build the same module; only the alias warns, once", () => {
        const preview = wasm(["--target", "wasi", "--wasi-preview", "1"]);
        assert.equal(preview.run.status, 0, preview.run.stderr);
        assert.doesNotMatch(preview.run.stderr, /warning/);
        const triple = wasm(["--target", "wasm32-wasip1"]);
        assert.equal(triple.run.status, 0, triple.run.stderr);
        assert.doesNotMatch(triple.run.stderr, /warning/);
        const old = wasm(["--target", "wasip1"]);
        assert.equal(old.run.status, 0, old.run.stderr);
        assert.equal(old.run.stderr.match(alias)?.length, 1, old.run.stderr);
        assert.deepEqual(triple.bytes, preview.bytes);
        assert.deepEqual(old.bytes, preview.bytes);
    });

    test("a name that contradicts --wasi-preview is refused", () => {
        for (const [target, preview] of [["wasip1", "2"], ["wasm32-wasip1", "2"], ["wasip2", "1"], ["wasm32-wasip2", "1"]]) {
            const run = perry(root, ["--target", target, "--wasi-preview", preview, "-o", "never.wasm"]);
            assert.notEqual(run.status, 0, target);
            assert.match(run.stderr, new RegExp(`--target ${target} .*contradicts --wasi-preview ${preview}`), run.stderr);
        }
        assert.equal(existsSync(join(root, "never.wasm")), false);
    });

    test("--wasi-preview on any other target, or none, is an error naming the flag", () => {
        for (const target of [["--target", "web"], ["--target", "web-legacy"], ["--target", "linux"], []]) {
            const run = perry(root, [...target, "--wasi-preview", "1", "-o", "never"]);
            assert.notEqual(run.status, 0, target.join(" "));
            assert.match(run.stderr, /--wasi-preview only applies to --target wasi/, run.stderr);
        }
    });

    test("any other preview is refused by the argument parser, which lists 1 and 2", () => {
        const run = perry(root, ["--target", "wasi", "--wasi-preview", "3", "-o", "never.wasm"]);
        assert.notEqual(run.status, 0);
        assert.match(run.stderr, /--wasi-preview/);
        assert.match(run.stderr, /possible values: 1, 2/);
    });
});
