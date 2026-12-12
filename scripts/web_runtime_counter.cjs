// Compile the documented example and exercise the real guest, not a JS State substitute.
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const { copyFileSync, mkdtempSync, rmSync } = require("node:fs");
const { tmpdir } = require("node:os");
const { join, resolve } = require("node:path");
const { chromium, webkit } = require("playwright-core");

async function check(engine, output) {
    const browser = await engine.launch();
    try {
        const page = await browser.newPage({ serviceWorkers: "block" });
        const errors = [];
        page.on("pageerror", error => errors.push(error.message));
        const origin = "https://perry.invalid";
        const assets = new Map(["index.html", "perry-host.js", "counter.wasm"].map(
            name => [origin + "/" + name, join(output, name)]
        ));
        await page.route("**/*", route => {
            const path = assets.get(route.request().url());
            return path ? route.fulfill({ path }) : route.abort();
        });
        await page.goto(origin + "/index.html");
        const button = page.getByRole("button", { name: "Increment" });
        await button.waitFor({ timeout: 10000 });
        assert.equal(await page.title(), "Counter");
        const label = page.locator("#perry-root span");
        assert.equal(await label.innerText(), "Count: 0");
        for (let n = 1; n <= 3; n++) {
            await button.click();
            await page.getByText("Count: " + n, { exact: true }).waitFor({ timeout: 3000 });
        }
        assert.equal(await label.innerText(), "Count: 3");
        await button.evaluate(element => {
            for (let i = 0; i < 27; i++) element.click();
        });
        await page.getByText("Count: 30", { exact: true }).waitFor({ timeout: 5000 });
        await page.evaluate(() => dispatchEvent(new PageTransitionEvent("pagehide", { persisted: false })));
        await page.locator('html[data-exit-code="0"]').waitFor({ state: "attached", timeout: 3000 });
        await button.click();
        assert.equal(await label.innerText(), "Count: 30");
        assert.deepEqual(errors, []);
        console.log(engine.name() + ": guest counter 0 -> 30, then disposed");
    } finally {
        await browser.close();
    }
}

async function main() {
    const compiler = resolve(process.env.PERRY_BIN || join(__dirname, "../target/release/perry"));
    const root = mkdtempSync(join(tmpdir(), "perry-counter-"));
    try {
        copyFileSync(join(__dirname, "../docs/examples/ui/counter.ts"), join(root, "counter.ts"));
        const output = join(root, "dist");
        execFileSync(compiler, ["compile", "--no-cache", "counter.ts", "--target", "web-runtime",
            "-o", output], { cwd: root, timeout: 120000, stdio: "inherit" });
        await check(chromium, output);
        await check(webkit, output);
    } finally {
        rmSync(root, { recursive: true, force: true });
    }
}

main().catch(error => {
    console.error(error);
    process.exitCode = 1;
});
