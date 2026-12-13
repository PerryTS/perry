// Exercise the final P1 installer, not just the native feature plan.
// A closed DOM program links neither the Unicode tables nor the JSON engine.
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
const letter = { unicode: true, json: true, label: "Mounted", stdout: "true false\n" };
const count = { unicode: false, json: false, label: "Count: 0", stdout: "" };
// A producer outside the closed set must find the engine: an empty hook is silent.
const parsing = { unicode: true, json: true, label: "Count: 0", stdout: "", clicks: ["Count: 7"] };
const parse = read => `
    import { App, Button, State, Text, VStack } from "perry/ui";
    const count = State(0);
    const inputs = ['{"a":7}', "[${"1000,".repeat(250)}7]"];
    App({ title: "Test", body: VStack(16, [
        Text(\`Count: \${count.value}\`),
        Button("Test property", () => count.set(${read})),
    ]) });
`;
// Every audited widget and setter family in one closed program.
const controls = `
    import { App, VStack, HStack, Text, Button, State, Spacer, Divider, Toggle, Slider, TextField,
        stateBindVisibility, stateBindTextfield, textSetString, textSetFontSize, textSetColor,
        setPadding, widgetSetMaxWidth, widgetSetBackgroundColor, widgetAddChild } from "perry/ui";
    const level = State(3);
    const on = State(false);
    const note = State("");
    const label = Text(\`Level: \${level.value}\`);
    textSetFontSize(label, 20);
    textSetColor(label, 0.1, 0.1, 0.1, 1);
    const toggled = Text("Toggle: unset");
    const echo = Text("Note: unset");
    const shown = Text("Shown");
    const hidden = Text("Hidden");
    stateBindVisibility(on, shown, hidden);
    const field = TextField("Note", (v: string) => textSetString(echo, \`Note: \${v}\`));
    stateBindTextfield(note, field);
    const body = VStack(8, [label,
        Slider(0, 10, (v: number) => level.set(v - 1)),
        Toggle("Visible", (v: boolean) => { on.set(v); textSetString(toggled, \`Toggle: \${v}\`); }),
        field, echo, toggled, shown, hidden,
        HStack(8, [Spacer(), Button("Fill", () => note.set("bound"), { color: "#ff0000", borderRadius: 4 })]),
    ], { padding: 8, backgroundColor: { r: 1, g: 1, b: 1, a: 1 } });
    widgetAddChild(body, Divider());
    setPadding(body, 16);
    widgetSetMaxWidth(body, 640);
    widgetSetBackgroundColor(body, 1, 1, 1, 1);
    App({ title: "Test", body });
`;
async function useControls(page) {
    const text = value => page.getByText(value, { exact: true }).waitFor({ timeout: 5000 });
    assert.equal(await page.getByText("Shown", { exact: true }).isVisible(), false);
    await page.getByRole("slider").fill("7");
    await text("Level: 6");
    await page.getByRole("checkbox").check();
    await text("Toggle: true");
    assert.equal(await page.getByText("Shown", { exact: true }).isVisible(), true);
    await page.getByPlaceholder("Note").fill("\\p{L} {\"a\":1}");
    await text("Note: \\p{L} {\"a\":1}");
    await page.getByRole("button", { name: "Fill" }).click();
    await page.waitForFunction(() => document.querySelector('input[placeholder="Note"]').value === "bound");
}
// The same widgets must not discharge a producer inside their callbacks.
const toggleOpen = body => `
    import { App, Text, Toggle, VStack, textSetString } from "perry/ui";
    const result = Text("Result: none");
    App({ title: "Test", body: VStack(8, [result, Toggle("Run", (on: boolean) => { ${body} })]) });
`;
const runToggle = value => async page => {
    await page.getByRole("checkbox").check();
    await page.getByText(value, { exact: true }).waitFor({ timeout: 5000 });
};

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
    `, { ...count, unicode: true, json: true, clicks: ["Count: 1", "Count: 0"] }],
    ["computed", `
        import { App, Button, State, Text, VStack } from "perry/ui";
        const key = State(0);
        App({ title: "Test", body: VStack(16, [
            Text(\`Count: \${key.value}\`),
            Button("Read", () => key.set("012"[key.value])),
        ]) });
    `, { ...count, unicode: true, json: true }],
    ["counter", counter, count],
    ["json-parse", parse("JSON.parse(inputs[0]).a"), parsing],
    ["json-computed", parse('(globalThis as any)["JS" + "ON"]["pa" + "rse"](inputs[0]).a'), parsing],
    // Over 1 kB an array parses lazily; indexing it reads through the tape hooks.
    ["json-lazy", parse("JSON.parse(inputs[1])[250]"), parsing],
    ["controls", controls, { unicode: false, json: false, label: "Level: 3", stdout: "", act: useControls }],
    ["toggle-regexp", toggleOpen(String.raw`
        const re = new RegExp("\\p{Letter}", "u");
        textSetString(result, "Result: " + re.test("Ω") + " " + re.test("9"));
    `), { unicode: true, json: true, label: "Result: none", stdout: "", act: runToggle("Result: true false") }],
    ["toggle-json", toggleOpen(`textSetString(result, "Result: " + JSON.stringify(JSON.parse("[1]")) + on);`),
        { unicode: true, json: true, label: "Result: none", stdout: "", act: runToggle("Result: [1]true") }],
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
        assert.equal(await label.first().innerText({ timeout: 10000 }), expected.label);
        await expected.act?.(page);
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
                assert.match(symbols, /\bjs_runtime_install_global_text\b/);
                const unicode = /\bjs_runtime_install_regex_unicode\b/.test(symbols);
                // The computed spelling installs the whole namespace, not the engine alone.
                const json = /\bjs_json_parse\b/.test(symbols);
                const wasm = readFileSync(join(root, name, "app.wasm"));
                console.log(name, mode, "unicode:", unicode, "json:", json,
                    "Node gzip-9:", gzipSync(wasm, { level: 9 }).length);
                assert.equal(unicode, expected.unicode, name + " " + mode);
                assert.equal(json, expected.json, name + " " + mode);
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
