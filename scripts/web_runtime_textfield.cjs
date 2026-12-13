// Exercise TextField typing and two-way binding against the WASIP1 guest, offline.
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const { mkdtempSync, rmSync, writeFileSync } = require("node:fs");
const { tmpdir } = require("node:os");
const { join, resolve } = require("node:path");
const { chromium, webkit } = require("playwright-core");

const program = `
import { App, VStack, TextField, Button, State, stateBindTextfield } from "perry/ui";
const text = State("start");
const field = TextField("Name", (value: string) => {
    console.log("typed", value);
    if (value === "up") text.set("UP");
});
stateBindTextfield(text, field);
App({ title: "Text", width: 400, height: 200, body: VStack(8, [
    field,
    Button("Set", () => { console.log("state", text.value); text.set("sét 🦀"); })
]) });
`;

async function check(browser, output) {
    const page = await browser.newPage({ serviceWorkers: "block" });
    const errors = [];
    page.on("pageerror", error => errors.push(error.message));
    const origin = "https://perry.invalid";
    const assets = new Map(["index.html", "perry-host.js", "text.wasm"].map(
        file => [origin + "/" + file, join(output, file)]
    ));
    await page.route("**/*", route => {
        const path = assets.get(route.request().url());
        return path ? route.fulfill({ path }) : route.abort();
    });
    await page.goto(origin + "/index.html");
    const input = page.getByPlaceholder("Name");
    const log = page.locator("#output");
    const logged = expected => page.waitForFunction(
        want => document.querySelector("#output").textContent === want, expected, { timeout: 5000 });
    const value = expected => page.waitForFunction(
        want => document.querySelector("input").value === want, expected, { timeout: 5000 });
    await input.waitFor({ timeout: 10000 });
    await value("start");

    // A burst queued in one browser turn keeps its order and the newest text.
    await input.evaluate(element => {
        for (const next of ["a", "ab", "héllo \u{1F980}"]) {
            element.value = next;
            element.dispatchEvent(new Event("input"));
        }
    });
    let expected = "typed a\ntyped ab\ntyped héllo \u{1F980}\n";
    await logged(expected);
    await value("héllo \u{1F980}");

    await input.fill("up");
    await value("UP");
    await page.getByRole("button").click();
    await value("sét 🦀");
    expected += "typed up\nstate UP\n";
    await logged(expected);

    const handle = await input.elementHandle();
    await page.evaluate(() => dispatchEvent(new PageTransitionEvent("pagehide", { persisted: false })));
    await page.locator('html[data-exit-code="0"]').waitFor({ state: "attached" });
    await handle.evaluate(element => element.dispatchEvent(new Event("input")));
    assert.equal(await log.textContent(), expected);
    assert.deepEqual(errors, []);
    await page.close();
}

async function main() {
    const compiler = resolve(process.env.PERRY_BIN || join(__dirname, "../target/release/perry"));
    const root = mkdtempSync(join(tmpdir(), "perry-textfield-"));
    try {
        writeFileSync(join(root, "text.ts"), program);
        const output = join(root, "text");
        execFileSync(compiler, ["compile", "--no-cache", "text.ts", "--target", "web-runtime",
            "-o", output], { cwd: root, timeout: 120000, stdio: "inherit" });
        for (const engine of [chromium, webkit]) {
            const browser = await engine.launch();
            try {
                await check(browser, output);
                console.log(engine.name() + ": TextField typing, binding and disposal");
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
