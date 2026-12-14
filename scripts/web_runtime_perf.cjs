// Measure the same UI programs on `--target web` and `--target web-runtime`.
// Report only: there are no thresholds. See docs/src/testing/web-runtime.md.
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const { createHash } = require("node:crypto");
const { once } = require("node:events");
const { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } = require("node:fs");
const { createServer } = require("node:http");
const { tmpdir } = require("node:os");
const { delimiter, extname, join, resolve } = require("node:path");
const { parseArgs } = require("node:util");
const { chromium, webkit } = require("playwright-core");

const ARMS = ["web", "web-runtime"];
const CLICKS = 200, INPUTS = 200;

const list = n => `import { App, VStack, Text, Button, State, widgetAddChild } from "perry/ui";
const count = State(0);
const items = VStack(4, []);
for (let i = 0; i < ${n}; i++) widgetAddChild(items, Button("Item " + i, () => count.set(count.value + 1)));
App({ title: "List", width: 400, height: 300, body: VStack(8, [Text(\`Count: \${count.value}\`), items]) });
`;
const slider = `import { App, VStack, Text, Slider, State } from "perry/ui";
const level = State(0);
App({ title: "Slider", width: 400, height: 300, body: VStack(8, [
    Text(\`Value: \${level.value}\`), Slider(0, 1000, (v: number) => level.set(v)),
]) });
`;
const workloads = () => ({
    counter: readFileSync(join(__dirname, "../docs/examples/ui/counter.ts"), "utf8"),
    "list-10": list(10),
    "list-100": list(100),
    "list-1000": list(1000),
    slider,
});

// Runs in the page before any script of either arm. Times are ms since navigation.
function probe() {
    const perf = window.__perf = {};
    const create = Document.prototype.createElement;
    Document.prototype.createElement = function (tag, ...rest) {
        if (tag === "button" || tag === "input") perf.firstCreate ??= performance.now();
        return create.call(this, tag, ...rest);
    };
    new MutationObserver((_, observer) => {
        if (!document.querySelector("#perry-root button, #perry-root input")) return;
        observer.disconnect();
        perf.mounted = performance.now();
        requestAnimationFrame(() => requestAnimationFrame(() => perf.painted = performance.now()));
    }).observe(document, { childList: true, subtree: true });
    const { compile, instantiate } = WebAssembly;
    WebAssembly.compile = async bytes => {
        perf.compileStart = performance.now();
        const module = await compile(bytes);
        perf.compiled = performance.now();
        return module;
    };
    WebAssembly.instantiate = async (source, imports) => {
        // Only web-runtime imports the UI from `env`.
        const run = imports.env?.perry_ui_app_run;
        if (run) imports.env.perry_ui_app_run = (...args) => {
            perf.appRun ??= performance.now();
            return run(...args);
        };
        const result = await instantiate(source, imports);
        perf.instantiated = performance.now();
        perf.memory = (result.instance ?? result).exports.memory;
        return result;
    };
}

// Runs in the page. `clicks` null means the slider workload.
async function interact({ clicks, inputs }) {
    const prefix = clicks ? "Count: " : "Value: ";
    const label = [...document.querySelectorAll("#perry-root span")]
        .find(element => element.textContent.startsWith(prefix));
    let writes = 0, expected, done;
    // Every label write replaces its text node, so records count State writes.
    new MutationObserver(records => {
        writes += records.length;
        if (label.textContent === expected) done();
    }).observe(label, { childList: true });
    const timed = (text, act) => new Promise((resolve, reject) => {
        const timeout = setTimeout(() => reject(new Error(`stuck at "${label.textContent}", want "${text}"`)), 30000);
        expected = text;
        let start;
        done = () => {
            expected = undefined;
            clearTimeout(timeout);
            resolve(performance.now() - start);
        };
        start = performance.now();
        act();
    });
    if (clicks) {
        const button = document.querySelector("#perry-root button");
        const samples = [];
        for (let n = 1; n <= clicks; n++) {
            // A click from a fresh frame, like a user's: back-to-back clicks would
            // nest zero timers and measure the browser's 4 ms clamp instead.
            await new Promise(requestAnimationFrame);
            samples.push(await timed(prefix + n, () => button.click()));
        }
        return { samples };
    }
    const input = document.querySelector("#perry-root input[type=range]");
    const ms = await timed(prefix + inputs, () => {
        for (let value = 1; value <= inputs; value++) {
            input.value = String(value);
            input.dispatchEvent(new Event("input"));
        }
    });
    return { sliderBacklogMs: ms, sliderCallbacks: writes };
}

function percentile(values, p) {
    const sorted = [...values].sort((a, b) => a - b);
    return sorted[Math.max(0, Math.ceil(sorted.length * p) - 1)];
}

async function sample(browser, url, workload) {
    const context = await browser.newContext({ serviceWorkers: "block" });
    try {
        await context.addInitScript(probe);
        const page = await context.newPage();
        const errors = [];
        page.on("pageerror", error => errors.push(error.message));
        await page.goto(url);
        await page.waitForFunction(() => window.__perf.painted, null, { timeout: 60000 });
        const isSlider = workload === "slider";
        const { samples, ...result } = await page.evaluate(interact,
            { clicks: isSlider ? null : CLICKS, inputs: INPUTS });
        const perf = await page.evaluate(() => ({ ...window.__perf, memory: window.__perf.memory.buffer.byteLength }));
        assert.deepEqual(errors, []);
        if (samples) {
            result.clickP50Ms = percentile(samples, 0.5);
            result.clickP95Ms = percentile(samples, 0.95);
        }
        result.firstPaintMs = perf.painted;
        result.createWidgetsMs = perf.mounted - perf.firstCreate;
        result.wasmMemoryBytes = perf.memory;
        if (perf.appRun !== undefined) {
            result.compileStartAtMs = perf.compileStart;
            result.compiledAtMs = perf.compiled;
            result.instantiatedAtMs = perf.instantiated;
            result.appRunAtMs = perf.appRun;
        }
        return result;
    } finally {
        await context.close();
    }
}

const sha256 = path => createHash("sha256").update(readFileSync(path)).digest("hex");

// web_runtime_size.py owns the raw/gzip/br definition.
function bytes(files) {
    const total = { raw: 0, gzip: 0, br: 0 };
    for (const file of files) {
        const profile = JSON.parse(execFileSync("python3",
            ["-B", join(__dirname, "web_runtime_size.py"), "--inspect", file]));
        for (const key in total) total[key] += profile[key];
    }
    return total;
}

function build(compiler, root) {
    const builds = {}, files = new Map();
    for (const [name, source] of Object.entries(workloads())) {
        for (const arm of ARMS) {
            const cwd = join(root, name, arm);
            mkdirSync(cwd, { recursive: true });
            writeFileSync(join(cwd, "app.ts"), source);
            const out = join(cwd, "dist");
            if (arm === "web") mkdirSync(out);
            execFileSync(compiler, ["compile", "--no-cache", "app.ts", "--target", arm,
                "-o", arm === "web" ? join(out, "index.html") : out],
            { cwd, timeout: 300000, stdio: ["ignore", 2, 2] });
            const paths = readdirSync(out).filter(file => !file.endsWith(".br")).map(file => {
                files.set(`/${name}/${arm}/${file}`, join(out, file));
                return join(out, file);
            });
            (builds[name] ??= {})[arm] = bytes(paths);
        }
    }
    return { builds, files };
}

async function serve(files) {
    const types = { ".html": "text/html", ".js": "text/javascript", ".wasm": "application/wasm" };
    const server = createServer((request, response) => {
        const path = files.get(request.url);
        if (!path) return response.writeHead(404).end();
        response.writeHead(200, {
            "Content-Type": types[extname(path)],
            "Cache-Control": "no-store",
            // Cross-origin isolation buys fine-grained performance.now().
            "Cross-Origin-Opener-Policy": "same-origin",
            "Cross-Origin-Embedder-Policy": "require-corp",
        }).end(readFileSync(path));
    });
    server.listen(0, "127.0.0.1");
    await once(server, "listening");
    return server;
}

async function main() {
    const { values } = parseArgs({ options: { runs: { type: "string", default: "3" } } });
    const runs = Number(values.runs);
    assert.ok(Number.isInteger(runs) && runs > 0, "--runs must be a positive integer");
    assert.ok(process.env.PERRY_RUNTIME_DIR, "set PERRY_RUNTIME_DIR to the wasm32-wasip1 archive directory");
    const compiler = resolve(process.env.PERRY_BIN || join(__dirname, "../target/release/perry"));
    // The compiler runs from a temp directory: a relative override would miss.
    process.env.PERRY_RUNTIME_DIR = resolve(process.env.PERRY_RUNTIME_DIR);
    const archive = join(process.env.PERRY_RUNTIME_DIR, "libperry_runtime.a");
    const toolDirs = [
        ...(process.env.WASI_SDK_PATH ? [join(process.env.WASI_SDK_PATH, "bin")] : []),
        ...process.env.PATH.split(delimiter),
    ];
    const report = {
        compilerSha256: sha256(compiler),
        archiveSha256: sha256(archive),
        wasmOpt: toolDirs.some(dir => existsSync(join(dir, "wasm-opt"))),
        runs,
        clicksPerRun: CLICKS,
        inputsPerRun: INPUTS,
        notes: [
            "compile/instantiate/appRun timestamps are web-runtime only: the legacy page compiles inside instantiate and imports no app_run.",
            "Click and backlog times end at the DOM write, not at paint.",
        ],
        browsers: {},
    };
    const root = mkdtempSync(join(tmpdir(), "perry-perf-"));
    let server;
    try {
        const { builds, files } = build(compiler, root);
        report.bytes = builds;
        server = await serve(files);
        const origin = "http://127.0.0.1:" + server.address().port;
        for (const engine of [chromium, webkit]) {
            const browser = await engine.launch();
            try {
                const page = await browser.newPage();
                assert.ok(await page.evaluate(() => typeof WebAssembly.promising === "function"),
                    engine.name() + " has no JSPI");
                await page.close();
                const samples = {};
                for (let run = 1; run <= runs; run++) {
                    for (const name of Object.keys(builds)) {
                        for (const arm of ARMS) {
                            console.error(`${engine.name()} run ${run}: ${name} ${arm}`);
                            ((samples[name] ??= {})[arm] ??= [])
                                .push(await sample(browser, `${origin}/${name}/${arm}/index.html`, name));
                        }
                    }
                }
                for (const arms of Object.values(samples)) {
                    for (const [arm, list] of Object.entries(arms)) {
                        arms[arm] = Object.fromEntries(Object.keys(list[0]).map(key => {
                            const column = list.map(result => result[key]);
                            const round = value => Math.round(value * 100) / 100;
                            return [key, { median: round(percentile(column, 0.5)), p95: round(percentile(column, 0.95)) }];
                        }));
                    }
                }
                report.browsers[engine.name()] = { version: browser.version(), workloads: samples };
            } finally {
                await browser.close();
            }
        }
        console.log(JSON.stringify(report, null, 2));
    } finally {
        server?.close();
        rmSync(root, { recursive: true, force: true });
    }
}

main().catch(error => {
    console.error(error);
    process.exitCode = 1;
});
