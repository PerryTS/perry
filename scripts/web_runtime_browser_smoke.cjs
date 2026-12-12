// Run with Node and an installed playwright-core browser; no server or downloads.
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const { mkdtempSync, rmSync, writeFileSync } = require("node:fs");
const { tmpdir } = require("node:os");
const { join, resolve } = require("node:path");
const { chromium, webkit } = require("playwright-core");

async function checkPage(engine, output) {
    const origin = "https://perry.invalid";
    const assets = new Map(["index.html", "perry-host.js", "smoke.wasm"].map(
        name => [origin + "/" + name, join(output, name)]
    ));
    const browser = await engine.launch();
    try {
        const context = await browser.newContext({ serviceWorkers: "block" });
        const requested = new Set();
        await context.route("**/*", route => {
            const path = assets.get(route.request().url());
            if (!path) return route.abort();
            requested.add(path);
            return route.fulfill({ path });
        });
        const page = await context.newPage();
        page.on("pageerror", error => console.error(error));
        await page.goto(origin + "/index.html");
        const finished = page.locator("html[data-exit-code]");
        const exit = await finished.getAttribute("data-exit-code", { timeout: 30000 });
        const outputText = page.locator("#output");
        await outputText.waitFor({ state: "visible" });
        const text = await outputText.innerText();
        assert.deepEqual(requested, new Set(assets.values()));
        assert.deepEqual({ text, exit }, { text: "start\ntimer\n", exit: "7" });
        console.log(`${engine.name()}: rendered start and timer; exit ${exit}`);
    } finally {
        await browser.close();
    }
}

async function main() {
    const name = process.argv[2] ?? "chromium";
    if (!["chromium", "webkit"].includes(name) || process.argv.length > 3) {
        throw new Error("Usage: node scripts/web_runtime_browser_smoke.cjs [chromium|webkit]");
    }
    const compiler = process.env.PERRY_BIN
        ? resolve(process.env.PERRY_BIN) : resolve(__dirname, "../target/release/perry");
    const root = mkdtempSync(join(tmpdir(), "perry-browser-"));
    try {
        const output = join(root, "page");
        writeFileSync(join(root, "smoke.ts"), `console.log("start");
setTimeout(() => {
    console.log("timer");
    process.exit(7);
}, 10);
`);
        execFileSync(compiler, ["compile", "--no-cache", "smoke.ts", "--target", "web-runtime",
            "-o", output], { cwd: root, timeout: 120000, stdio: "inherit" });
        await checkPage(name === "chromium" ? chromium : webkit, output);
    } finally {
        rmSync(root, { recursive: true, force: true });
    }
}

main().catch(error => {
    console.error(error);
    process.exitCode = 1;
});
