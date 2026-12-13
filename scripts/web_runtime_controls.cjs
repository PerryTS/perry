// Exercise the documented controls against the WASIP1 guest without network access.
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const { copyFileSync, mkdtempSync, rmSync, writeFileSync } = require("node:fs");
const { tmpdir } = require("node:os");
const { join, resolve } = require("node:path");
const { chromium, webkit } = require("playwright-core");

const mixed = `
import { App, VStack, Text, Toggle, Slider, Button, State, stateBindVisibility } from "perry/ui";
const enabled = State(false);
const level = State(-2);
const total = State(0);
const on = Text("ON");
const off = Text("OFF");
stateBindVisibility(enabled, on, off);
App({ title: "Mixed", width: 400, height: 300, body: VStack(6, [
    Toggle("Visible", (v: boolean) => { console.log("toggle", typeof v, v); enabled.set(v); }),
    Slider(-2, 0, (v: number) => { console.log("slider", typeof v, v); level.set(v); }),
    Button("Record", () => {
        console.log("record", enabled.value, level.value);
        total.set(total.value + 1);
    }),
    Text(\`Recorded: \${total.value}\`), on, off
]) });
`;

// Each slider callback takes about 1 ms so a long burst exceeds the pump's frame budget.
const burst = `
import { App, VStack, Text, Slider, Button, TextField, State } from "perry/ui";
const level = State(0);
const clicks = State(0);
App({ title: "Burst", width: 400, height: 300, body: VStack(6, [
    Slider(0, 1000, (v: number) => {
        const start = Date.now();
        while (Date.now() - start < 1) {}
        console.log("slider", v);
        Promise.resolve().then(() => console.log("micro", v));
        level.set(v);
    }),
    Button("Click", () => {
        console.log("click");
        queueMicrotask(() => console.log("micro click"));
        clicks.set(clicks.value + 1);
    }),
    TextField("Note", (v: string) => console.log("typed", v)),
    Text(\`Value: \${level.value}\`), Text(\`Clicks: \${clicks.value}\`)
]) });
`;

async function checkBurst(page, detach) {
    const text = value => page.getByText(value, { exact: true });
    const output = page.locator("#output");
    await text("Value: 0").waitFor();
    await page.evaluate(detach => {
        const slider = document.querySelector('input[type="range"]');
        const button = document.querySelector("button");
        const field = document.querySelector('input:not([type="range"])');
        for (let value = 1; value <= 150; value++) {
            slider.value = String(value);
            slider.dispatchEvent(new Event("input"));
            if (!detach && value % 50 === 0) {
                button.click();
                field.value = "t" + value;
                field.dispatchEvent(new Event("input"));
            }
        }
        if (detach) {
            button.click();
            // Remove the slider while most of its input is still queued.
            setTimeout(() => slider.remove(), 20);
            return;
        }
        const later = window.setTimeout.bind(window);
        window.hostTimers = 0;
        window.setTimeout = (...args) => (window.hostTimers++, later(...args));
        later(() => window.midway = document.querySelector("#perry-root").textContent, 0);
    }, detach);
    const lines = (from, to) => Array.from({ length: to - from + 1 },
        (_, i) => `slider ${from + i}\nmicro ${from + i}\n`).join("");
    const click = "click\nmicro click\n";
    if (detach) {
        await text("Clicks: 1").waitFor();
        const log = await output.textContent();
        const ran = log.split("\n").filter(line => line.startsWith("slider ")).length;
        assert.ok(ran > 0 && ran < 150, `${ran} inputs ran before detach`);
        assert.equal(log, lines(1, ran) + click);
        assert.equal(await page.evaluate(() => window.released.size), 1);
    } else {
        await text("Clicks: 3").waitFor();
        await page.waitForFunction(() => document.querySelector("#output").textContent.includes("typed t150"));
        assert.equal(await output.textContent(),
            [1, 51, 101].map(from => lines(from, from + 49) + click + `typed t${from + 49}\n`).join(""));
        assert.equal(await text("Value: 150").isVisible(), true);
        // The pump neither waits on a timer per event nor holds the page for the whole burst.
        assert.equal(await page.evaluate(() => window.hostTimers), 0);
        assert.equal(await page.evaluate(() => window.midway.includes("Value: 150")), false);
    }
    await page.evaluate(() => dispatchEvent(new PageTransitionEvent("pagehide", { persisted: false })));
    await page.locator('html[data-exit-code="0"]').waitFor({ state: "attached" });
}

async function checkMixed(page, detach) {
    const text = value => page.getByText(value, { exact: true });
    const output = page.locator("#output");
    await text("OFF").waitFor();
    assert.equal(await page.getByRole("slider").getAttribute("max"), "0");
    // Queue the entire burst in one browser turn, before the guest can drain it.
    await page.evaluate(() => {
        const toggle = document.querySelector('input[type="checkbox"]');
        const slider = document.querySelector('input[type="range"]');
        const button = document.querySelector("button");
        window.record = (value, remove = false) => {
            toggle.click();
            slider.value = String(value);
            slider.dispatchEvent(new Event("input"));
            if (remove) {
                toggle.closest("label").remove();
                slider.remove();
            }
            button.click();
        };
        window.record(-1.25);
        window.record(0);
    });
    await text("Recorded: 2").waitFor();
    const fifo = "toggle boolean true\nslider number -1.25\nrecord true -1.25\n"
        + "toggle boolean false\nslider number 0\nrecord false 0\n";
    assert.equal(await output.textContent(), fifo);
    await page.getByRole("checkbox").check();
    await text("ON").waitFor();
    let before = fifo + "toggle boolean true\n";
    if (detach) {
        await page.evaluate(() => window.record(-1, true));
        await text("Recorded: 3").waitFor();
        assert.equal(await page.evaluate(() => window.released.size), 2);
        await page.evaluate(() => window.record(-1.5));
        await text("Recorded: 4").waitFor();
        before += "record true 0\nrecord true 0\n";
        assert.equal(await output.textContent(), before);
    }
    await page.evaluate(() => {
        window.record(-1.5);
        dispatchEvent(new PageTransitionEvent("pagehide", { persisted: false }));
    });
    await page.locator('html[data-exit-code="0"]').waitFor({ state: "attached" });
    await page.evaluate(() => window.record(-2));
    assert.equal(await output.textContent(), before);
    assert.equal(await text("ON").isVisible(), true);
}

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
        window.released = new Set();
        const instantiate = WebAssembly.instantiate;
        WebAssembly.instantiate = async (...args) => {
            const { exports } = await instantiate(...args);
            const release = id => {
                const result = exports.perry_web_callback_release(id);
                if (result === 1) window.released.add(id);
                return result;
            };
            return { exports: { ...exports, perry_web_callback_release: release } };
        };
    });
    await page.goto(origin + "/index.html");
    if (name === "mixed") await checkMixed(page, detach);
    else if (name === "burst") await checkBurst(page, detach);
    else await checkExample(page, name, detach);
    assert.deepEqual(errors, []);
    await page.close();
}

async function checkExample(page, name, detach) {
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
        await page.waitForFunction(() => window.released.size === 1, null, { timeout: 3000 });
        await handle.evaluate(emit);
    }
    await page.evaluate(() => dispatchEvent(new PageTransitionEvent("pagehide", { persisted: false })));
    await page.locator('html[data-exit-code="0"]').waitFor({ state: "attached", timeout: 3000 });
    await handle.evaluate(emit);
    assert.equal(await label.innerText(), expected);
}

async function main() {
    const compiler = resolve(process.env.PERRY_BIN || join(__dirname, "../target/release/perry"));
    const root = mkdtempSync(join(tmpdir(), "perry-controls-"));
    try {
        for (const name of ["toggle", "slider", "mixed", "burst"]) {
            const file = name + ".ts";
            const source = { mixed, burst }[name];
            if (source) writeFileSync(join(root, file), source);
            else copyFileSync(join(__dirname, "../docs/examples/ui/widgets", file), join(root, file));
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
