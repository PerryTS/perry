// Exercise the documented controls against the WASIP1 guest without network access.
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const { copyFileSync, mkdtempSync, rmSync } = require("node:fs");
const { tmpdir } = require("node:os");
const { join, resolve } = require("node:path");
const { chromium, webkit } = require("playwright-core");

async function check(browser, output, name, detach) {
    const page = await browser.newPage({ serviceWorkers: "block" });
    const errors = [];
    page.on("pageerror", error => errors.push(error.message));
    const origin = "https://perry.invalid";
    const assets = new Map(["index.html", "perry-host.js", name + ".wasm"].map(
        file => [origin + "/" + file, join(output, file)]
    ));
    await page.route("**/*", route => {
        const path = assets.get(route.request().url());
        return path ? route.fulfill({ path }) : route.abort();
    });
    // Observe a successful guest release before dispatching on the detached node.
    await page.addInitScript(() => {
        const instantiate = WebAssembly.instantiate;
        WebAssembly.instantiate = async (...args) => {
            const { exports } = await instantiate(...args);
            const release = id => {
                window.released = exports.perry_web_callback_release(id);
                return window.released;
            };
            return { exports: { ...exports, perry_web_callback_release: release } };
        };
    });
    await page.goto(origin + "/index.html");
    const toggle = name === "toggle";
    const input = toggle ? page.getByRole("checkbox", { name: "Enable notifications" })
        : page.getByRole("slider");
    await input.waitFor({ timeout: 10000 });
    const label = page.locator("#perry-root div > span");
    const changed = toggle ? "Enabled: true" : "Value: 37.5";
    assert.equal(await label.innerText(), toggle ? "Enabled: false" : "Value: 50");
    if (toggle) {
        await input.check();
    } else {
        assert.equal(await input.inputValue(), "0");
        await input.fill("37.5");
    }
    await page.getByText(changed, { exact: true }).waitFor({ timeout: 3000 });
    if (toggle) await input.uncheck();
    else await input.fill("0");
    const expected = toggle ? "Enabled: false" : "Value: 0";
    await page.getByText(expected, { exact: true }).waitFor({ timeout: 3000 });
    const emit = element => {
        if (element.type === "checkbox") element.click();
        else {
            element.value = "99";
            element.dispatchEvent(new Event("input"));
        }
    };
    const handle = await input.elementHandle();
    if (detach) {
        await handle.evaluate(element => {
            const control = element.closest("label") || element;
            control.remove();
        });
        await page.waitForFunction(() => window.released === 1, null, { timeout: 3000 });
        await handle.evaluate(emit);
    }
    await page.evaluate(() => dispatchEvent(new PageTransitionEvent("pagehide", { persisted: false })));
    await page.locator('html[data-exit-code="0"]').waitFor({ state: "attached", timeout: 3000 });
    await handle.evaluate(emit);
    assert.equal(await label.innerText(), expected);
    assert.deepEqual(errors, []);
    await page.close();
}

async function main() {
    const compiler = resolve(process.env.PERRY_BIN || join(__dirname, "../target/release/perry"));
    const root = mkdtempSync(join(tmpdir(), "perry-controls-"));
    try {
        for (const name of ["toggle", "slider"]) {
            const file = name + ".ts";
            copyFileSync(join(__dirname, "../docs/examples/ui/widgets", file), join(root, file));
            const output = join(root, name);
            execFileSync(compiler, ["compile", "--no-cache", file, "--target", "web-runtime",
                "-o", output], { cwd: root, timeout: 120000, stdio: "inherit" });
            for (const engine of [chromium, webkit]) {
                const browser = await engine.launch();
                try {
                    await check(browser, output, name, true);
                    await check(browser, output, name, false);
                    console.log(engine.name() + ": " + name + " updates, detach and disposal");
                } finally {
                    await browser.close();
                }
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
