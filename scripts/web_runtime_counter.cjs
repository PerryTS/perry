// Compile the documented example and exercise the real guest, not a JS State substitute.
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const { copyFileSync, mkdtempSync, readFileSync, rmSync, writeFileSync } = require("node:fs");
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
        // Delay mounting the guest's button until an unrelated removal has been observed.
        await page.addInitScript(() => {
            const instantiate = WebAssembly.instantiate;
            WebAssembly.instantiate = (module, imports) => {
                const env = imports.env;
                const create = env.perry_dom_create;
                const add = env.perry_ui_widget_add_child;
                let pending;
                env.perry_dom_create = (node, ...args) => {
                    pending = BigInt(node);
                    create(node, ...args);
                };
                env.perry_ui_widget_add_child = (parent, child) => {
                    if (child !== pending) return add(parent, child);
                    window.mountButton = () => add(parent, child);
                };
                return instantiate(module, imports);
            };
        });
        await page.goto(origin + "/index.html");
        await page.locator("#perry-root span").waitFor({ timeout: 10000 });
        await page.evaluate(async () => {
            document.body.appendChild(document.createElement("div")).remove();
            await new Promise(resolve => setTimeout(resolve, 0));
            window.mountButton();
        });
        assert.equal(await page.locator("#perry-root button").count(), 1);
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
        const source = join(root, "counter.ts");
        const example = join(__dirname, "../docs/examples/ui/counter.ts");
        copyFileSync(example, source);
        const output = join(root, "dist");
        const compile = () => execFileSync(compiler, ["compile", "--no-cache", "counter.ts", "--target", "web-runtime",
            "-o", output], { cwd: root, timeout: 120000, stdio: "inherit" });
        compile();
        await check(chromium, output);
        await check(webkit, output);
        const host = () => readFileSync(join(output, "perry-host.js"), "utf8");
        const ui = host();
        writeFileSync(source, 'console.log("plain");\n');
        compile();
        assert.doesNotMatch(host(), /function createPerryDomSession/);
        copyFileSync(example, source);
        compile();
        assert.equal(host(), ui);
    } finally {
        rmSync(root, { recursive: true, force: true });
    }
}

module.exports = { check };

if (require.main === module) {
    main().catch(error => {
        console.error(error);
        process.exitCode = 1;
    });
}
