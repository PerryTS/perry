// Which engines the final link installs per program, and that the programs still behave.
// A closed DOM program links neither the Unicode tables nor the JSON engine.
import assert from "node:assert/strict";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { before, describe, test } from "node:test";
import { gzipSync } from "node:zlib";
import { compile, dispose, eachEngine, example, program, workspace, until } from "./harness.mjs";

const counter = readFileSync(example("counter.ts"), "utf8");
const ui = 'import { App, Text } from "perry/ui";\n';
const mount = 'App({ title: "Test", body: Text("Mounted") });\n';
const probe = 'console.log(re.test("Ω"), re.test("9"));\n';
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
const controls = readFileSync(program("closed-controls.ts"), "utf8");
async function useControls(page) {
    const text = value => page.getByText(value, { exact: true }).waitFor();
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
const groups = readFileSync(program("closed-groups.ts"), "utf8");
async function useGroups(page) {
    await page.getByRole("button", { name: "Run" }).click();
    await page.getByText("lazy 1", { exact: true }).waitFor();
}
// The same widgets must not discharge a producer inside their callbacks.
const toggleOpen = body => `
    import { App, Text, Toggle, VStack, textSetString } from "perry/ui";
    const result = Text("Result: none");
    App({ title: "Test", body: VStack(8, [result, Toggle("Run", (on: boolean) => { ${body} })]) });
`;
const runToggle = value => async page => {
    await page.getByRole("checkbox").check();
    await page.getByText(value, { exact: true }).waitFor();
};

const cases = [
    ["literal", ui + String.raw`const re = /\p{Letter}/u;` + probe + mount, letter],
    ["dynamic", ui + String.raw`
        function make(pattern: string) { return new RegExp(pattern, "u"); }
        const re = make("\\p{Letter}");
    ` + probe + mount, letter],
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
    ["groups", groups, { unicode: false, json: false, label: "Mounted", stdout: "", act: useGroups }],
    ["toggle-regexp", toggleOpen(String.raw`
        const re = new RegExp("\\p{Letter}", "u");
        textSetString(result, "Result: " + re.test("Ω") + " " + re.test("9"));
    `), { unicode: true, json: true, label: "Result: none", stdout: "", act: runToggle("Result: true false") }],
    ["toggle-json", toggleOpen(`textSetString(result, "Result: " + JSON.stringify(JSON.parse("[1]")) + on);`),
        { unicode: true, json: true, label: "Result: none", stdout: "", act: runToggle("Result: [1]true") }],
];

// Compiles without a cache, then cold and warm, recording what each link installed.
function build(root, source) {
    mkdirSync(root);
    writeFileSync(join(root, "app.ts"), source);
    let dir;
    const links = ["uncached", "cold", "warm"].map(mode => {
        writeFileSync(join(root, "link.map"), "");
        dir = compile(root, join(root, "app.ts"), {
            out: "dist", args: mode === "uncached" ? ["--no-cache"] : [],
            env: { PERRY_EXTRA_LINK_ARGS: "-Map=link.map" },
        });
        const symbols = readFileSync(join(root, "link.map"), "utf8");
        return {
            mode,
            callbacks: /perry_web_callback_invoke/.test(symbols),
            globalText: /\bjs_runtime_install_global_text\b/.test(symbols),
            unicode: /\bjs_runtime_install_regex_unicode\b/.test(symbols),
            // The computed spelling installs the whole namespace, not the engine alone.
            json: /\bjs_json_parse\b/.test(symbols),
            gzip: gzipSync(readFileSync(join(dir, "app.wasm")), { level: 9 }).length,
        };
    });
    return { dir, links };
}

describe("Unicode and JSON engine selection", () => {
    const root = workspace(), built = new Map();
    // Built in each case's own before(), once: a compile failure stays with its case.
    const bundle = (name, source) => {
        if (!built.has(name)) {
            try {
                built.set(name, build(join(root, name), source));
            } catch (error) {
                built.set(name, { error });
            }
        }
        const result = built.get(name);
        if (result.error) throw result.error;
        return result;
    };

    for (const [name, source, { unicode, json }] of cases) {
        describe(`link of ${name}`, () => {
            let links;
            before(() => ({ links } = bundle(name, source)));
            test(`links ${name} with the engines it needs`, t => {
                for (const { gzip, ...link } of links) {
                    assert.deepEqual(link, { mode: link.mode, callbacks: true, globalText: true, unicode, json });
                    t.diagnostic(`${name} ${link.mode} gzip-9: ${gzip}`);
                }
            });
        });
    }

    eachEngine(({ open }) => {
        for (const [name, source, expected] of cases) {
            describe(`${name} page`, () => {
                let dir;
                before(() => ({ dir } = bundle(name, source)));
                test(name, async t => {
                    const { page } = await open(t, dir);
                    const label = page.locator("#perry-root span");
                    assert.equal(await label.first().innerText(), expected.label);
                    await expected.act?.(page);
                    for (const text of expected.clicks ?? []) {
                        await page.getByRole("button", { name: "Test property" }).click();
                        await page.getByText(text, { exact: true }).waitFor();
                        assert.equal(await label.innerText(), text);
                    }
                    await dispose(page);
                    await until(page.printed, expected.stdout);
                });
            });
        }
    });
});
