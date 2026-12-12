// Exercise paired and standalone visibility bindings on the same guest state.
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const { mkdtempSync, rmSync, writeFileSync } = require("node:fs");
const { tmpdir } = require("node:os");
const { join, resolve } = require("node:path");
const { chromium, webkit } = require("playwright-core");

const source = `import { App, VStack, Text, Button, State, stateBindVisibility } from "perry/ui"
const flag = State(0)
const yes = VStack(4, [Text("Yes")])
const no = Text("No")
const extra = Text("Extra")
stateBindVisibility(flag, yes, no)
stateBindVisibility(flag, extra, 0)
App({
    title: "Visibility", width: 400, height: 300,
    body: VStack(16, [
        yes, no, extra,
        Button("Flip", () => flag.set(1 - flag.value)),
    ]),
})
`;

async function check(engine, output, restricted) {
    const browser = await engine.launch();
    try {
        const page = await browser.newPage({ serviceWorkers: "block" });
        const errors = [];
        page.on("pageerror", error => errors.push(error.message));
        const origin = "https://perry.invalid";
        const assets = new Map(["index.html", "perry-host.js", "visibility.wasm"].map(
            name => [origin + "/" + name, join(output, name)]
        ));
        await page.route("**/*", route => {
            const path = assets.get(route.request().url());
            if (!path) return route.abort();
            if (restricted && route.request().resourceType() === "document") {
                return route.fulfill({ path, headers: { "Content-Security-Policy": "style-src 'self'" } });
            }
            return route.fulfill({ path });
        });
        await page.goto(origin + "/index.html");
        const yes = page.getByText("Yes", { exact: true });
        const no = page.getByText("No", { exact: true });
        const extra = page.getByText("Extra", { exact: true });
        const flip = page.getByRole("button", { name: "Flip" });
        await yes.waitFor({ state: "attached", timeout: 10000 });
        await extra.waitFor({ state: "attached", timeout: 10000 });
        await no.waitFor({ timeout: 10000 });
        assert.equal(await yes.isVisible(), false);
        assert.equal(await extra.isVisible(), false);
        for (const visible of [true, false, true]) {
            await flip.click();
            await (visible ? yes : no).waitFor({ timeout: 3000 });
            assert.equal(await yes.evaluate(el => getComputedStyle(el.parentElement).display),
                visible ? "flex" : "none");
            assert.equal(await no.isVisible(), !visible);
            assert.equal(await extra.isVisible(), visible);
        }
        await page.evaluate(() => dispatchEvent(new PageTransitionEvent("pagehide", { persisted: false })));
        await page.locator('html[data-exit-code="0"]').waitFor({ state: "attached", timeout: 3000 });
        await flip.click();
        assert.equal(await yes.isVisible(), true);
        assert.equal(await no.isVisible(), false);
        assert.equal(await extra.isVisible(), true);
        assert.deepEqual(errors, []);
        const mode = restricted ? " (style-src 'self')" : "";
        console.log(engine.name() + mode + ": visibility toggled, flex restored, click after teardown ignored");
    } finally {
        await browser.close();
    }
}

async function main() {
    const compiler = resolve(process.env.PERRY_BIN || join(__dirname, "../target/release/perry"));
    const root = mkdtempSync(join(tmpdir(), "perry-visibility-"));
    try {
        writeFileSync(join(root, "visibility.ts"), source);
        const output = join(root, "dist");
        execFileSync(compiler, ["compile", "--no-cache", "visibility.ts", "--target", "web-runtime",
            "-o", output], { cwd: root, timeout: 120000, stdio: "inherit" });
        for (const engine of [chromium, webkit]) {
            await check(engine, output, false);
            await check(engine, output, true);
        }
    } finally {
        rmSync(root, { recursive: true, force: true });
    }
}

main().catch(error => {
    console.error(error);
    process.exitCode = 1;
});
