// Exercise the final P1 installer, not just the native feature plan.
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const { mkdtempSync, readFileSync, rmSync, writeFileSync } = require("node:fs");
const { tmpdir } = require("node:os");
const { join, resolve } = require("node:path");
const { gzipSync } = require("node:zlib");
const { chromium, webkit } = require("playwright-core");

const counter = readFileSync(join(__dirname, "../docs/examples/ui/counter.ts"), "utf8");
const ui = 'import { App, Text } from "perry/ui";\n';
const mount = 'App({ title: "Test", body: Text("Mounted") });\n';
const test = 'console.log(re.test("Ω"), re.test("9"));\n';
const letter = { installed: true, label: "Mounted", stdout: "true false\n" };
const count = { installed: false, label: "Count: 0", stdout: "" };
const cases = [
    ["literal", ui + String.raw`const re = /\p{Letter}/u;` + test + mount, letter],
    ["dynamic", ui + String.raw`
        function make(pattern: string) { return new RegExp(pattern, "u"); }
        const re = make("\\p{Letter}");
    ` + test + mount, letter],
    ["callback", `
        import { App, Button, State, Text, VStack } from "perry/ui";
        const count = State(0);
        App({ title: "Test", body: VStack(16, [
            Text(\`Count: \${count.value}\`),
            Button("Test property", () => {
                const patterns = ["\\\\p{Letter}", "\\\\p{Number}"];
                const re = new RegExp(patterns[count.value], "u");
                count.set(re.test("Ω") ? 1 : 0);
            }),
        ]) });
    `, { ...count, installed: true, clicks: ["Count: 1", "Count: 0"] }],
    ["computed", `
        import { App, Button, State, Text, VStack } from "perry/ui";
        const key = State(0);
        App({ title: "Test", body: VStack(16, [
            Text(\`Count: \${key.value}\`),
            Button("Read", () => key.set("012"[key.value])),
        ]) });
    `, { ...count, installed: true }],
    ["counter", counter, count],
];

async function check(browser, output, expected) {
    const page = await browser.newPage({ serviceWorkers: "block" });
    try {
        const errors = [];
        page.on("pageerror", error => errors.push(error.message));
        const origin = "https://perry.invalid/";
        const assets = new Map(["index.html", "perry-host.js", "app.wasm"].map(
            name => [origin + name, join(output, name)]
        ));
        await page.route("**/*", route => {
            const path = assets.get(route.request().url());
            return path ? route.fulfill({ path }) : route.abort();
        });
        await page.goto(origin + "index.html");
        const label = page.locator("#perry-root span");
        assert.equal(await label.innerText({ timeout: 10000 }), expected.label);
        for (const text of expected.clicks ?? []) {
            await page.getByRole("button", { name: "Test property" }).click();
            await page.getByText(text, { exact: true }).waitFor({ timeout: 5000 });
            assert.equal(await label.innerText(), text);
        }
        await page.evaluate(() => dispatchEvent(new PageTransitionEvent("pagehide", { persisted: false })));
        await page.locator('html[data-exit-code="0"]').waitFor({ state: "attached", timeout: 3000 });
        assert.equal(await page.locator("#output").textContent(), expected.stdout);
        assert.deepEqual(errors, []);
    } finally {
        await page.close();
    }
}

async function main() {
    const compiler = resolve(process.env.PERRY_BIN || join(__dirname, "../target/release/perry"));
    const root = mkdtempSync(join(tmpdir(), "perry-unicode-"));
    try {
        for (const [name, source, expected] of cases) {
            writeFileSync(join(root, "app.ts"), source);
            for (const mode of ["uncached", "cold", "warm"]) {
                const map = "link.map";
                writeFileSync(join(root, map), "");
                const args = ["compile", "app.ts", "--target", "web-runtime", "-o", name];
                if (mode === "uncached") args.push("--no-cache");
                execFileSync(compiler, args, { cwd: root, timeout: 120000,
                    env: { ...process.env, PERRY_EXTRA_LINK_ARGS: "-Map=" + map } });
                const symbols = readFileSync(join(root, map), "utf8");
                assert.match(symbols, /perry_web_callback_invoke/);
                assert.match(symbols, /\bjs_runtime_install_json_engine\b/);
                assert.match(symbols, /\bjs_runtime_install_global_text\b/);
                const installed = /\bjs_runtime_install_regex_unicode\b/.test(symbols);
                const wasm = readFileSync(join(root, name, "app.wasm"));
                console.log(name, mode, "unicode:", installed, "Node gzip-9:", gzipSync(wasm, { level: 9 }).length);
                assert.equal(installed, expected.installed, name + " " + mode);
            }
        }
        for (const engine of [chromium, webkit]) {
            const browser = await engine.launch();
            try {
                for (const [name, , expected] of cases) await check(browser, join(root, name), expected);
                console.log(engine.name() + ": Unicode controls and counter passed");
            } finally {
                await browser.close();
            }
        }
    } finally {
        rmSync(root, { recursive: true, force: true });
    }
}

main().catch(error => {
    console.error(error);
    process.exitCode = 1;
});
