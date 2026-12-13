// Compile the documentation examples unchanged and exercise the real guest imports.
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const { mkdtempSync, rmSync, writeFileSync } = require("node:fs");
const { tmpdir } = require("node:os");
const { join, resolve } = require("node:path");
const { chromium, webkit } = require("playwright-core");

async function styles(locator, expected) {
  const actual = await locator.evaluate((element, properties) => {
    const css = getComputedStyle(element);
    return Object.fromEntries(properties.map(key => [key, css[key]]));
  }, Object.keys(expected));
  assert.deepEqual(actual, expected);
}

const examples = {
  async "layout/nesting"(page) {
    const divider = page.getByRole("separator");
    assert.deepEqual(await divider.evaluate(el => [
      el.previousElementSibling.textContent, el.nextElementSibling.textContent,
    ]), ["My AppSettings", "Welcome!Action 1Action 2"]);
    const box = await divider.boundingBox();
    assert.ok(box.width > 0 && box.height > 0);
  },
  async "layout/max-width"(page) {
    const column = page.locator("#perry-root > div > div");
    await styles(column, { padding: "32px", maxWidth: "720px" });
    for (const width of [1000, 480]) {
      await page.setViewportSize({ width, height: 500 });
      const parent = await page.locator("#perry-root > div").boundingBox();
      const box = await column.boundingBox();
      assert.equal(box.width, Math.min(720, parent.width));
      assert.equal(box.x - parent.x, (parent.width - box.width) / 2);
    }
  },
  async "styling/counter_card"(page) {
    const card = page.locator("#perry-root > div");
    await styles(card, { padding: "40px", borderRadius: "16px", backgroundColor: "rgb(255, 255, 255)" });
    await styles(page.getByText("Counter"), { fontSize: "28px", color: "rgb(25, 25, 25)" });
    const plus = page.getByRole("button", { name: "+" });
    await styles(plus, { borderRadius: "20px", backgroundColor: "rgb(52, 198, 88)" });
    await plus.click();
    await styles(page.getByText("1", { exact: true }), {
      fontSize: "48px", fontFamily: "monospaced", color: "rgb(0, 121, 255)",
    });
    await page.getByRole("button", { name: "-" }).click();
    await page.getByText("0", { exact: true }).waitFor();
  },
  async "styling/dynamic_color"(page) {
    const buttons = page.getByRole("button");
    await buttons.last().waitFor();
    assert.deepEqual(await buttons.allTextContents(), ["Primary", "Delete"]);
    async function checkColors() {
      const common = { color: "rgb(255, 255, 255)", padding: "12px", borderRadius: "8px" };
      await styles(buttons.first(), { ...common, backgroundColor: "rgb(59, 130, 246)" });
      await styles(buttons.last(), { ...common, backgroundColor: "rgb(255, 0, 0)" });
    }
    await checkColors();
    await buttons.first().click();
    await buttons.last().click();
    await checkColors();
  },
  async "widgets/text"(page) {
    await styles(page.getByText("Hello, World!"), {
      fontSize: "18px", color: "rgb(51, 51, 51)", fontFamily: "Menlo",
    });
    await styles(page.getByText("Bold"), { fontSize: "20px", fontWeight: "900" });
  },
  async "styling/shadow"(page) {
    await styles(page.getByRole("button"), {
      padding: "16px 24px", borderRadius: "12px", boxShadow: "rgba(0, 0, 0, 0.25) 0px 4px 12px 0px",
    });
  },
  async "styling/style_props"(page) {
    await styles(page.getByRole("button", { name: "Save" }), {
      borderTopWidth: "1px", borderTopStyle: "solid", borderTopColor: "rgba(0, 0, 0, 0.1)", opacity: "0.95",
    });
  },
  async "styling/button_inline_style"(page) {
    const save = page.getByRole("button", { name: "Save" });
    await styles(save, { borderTopWidth: "1px", borderTopColor: "rgba(0, 0, 0, 0.1)", pointerEvents: "auto" });
    assert.equal(await save.getAttribute("title"), "Save the current document");
    assert.equal(await save.isEnabled(), true);
    await save.click();
    await page.locator("#output", { hasText: "saved" }).waitFor({ state: "attached" });
  },
  async disabled(page) {
    const button = page.getByRole("button", { name: "Disabled" });
    await button.waitFor();
    assert.equal(await button.isDisabled(), true);
    await styles(button, { opacity: "0.5", pointerEvents: "none" });
    await button.evaluate(element => element.click());
    await page.getByRole("button", { name: "Report" }).click();
    await page.locator("#output", { hasText: "reported" }).waitFor({ state: "attached" });
    assert.equal((await page.locator("#output").textContent()).trim(), "reported");
  },
  async "styling/stack_inline_style"(page) {
    const stacks = page.locator("#perry-root > div > div");
    await styles(stacks.first(), {
      padding: "16px", borderRadius: "12px", boxShadow: "rgba(0, 0, 0, 0.1) 0px 2px 8px 0px",
    });
    await styles(stacks.last(), {
      padding: "8px 16px", borderRadius: "6px", backgroundColor: "rgb(51, 51, 51)",
    });
  },
};

async function check(engine, root) {
  const browser = await engine.launch();
  try {
    for (const [name, verify] of Object.entries(examples)) {
      const page = await browser.newPage({ serviceWorkers: "block" });
      page.setDefaultTimeout(10000);
      const errors = [];
      page.on("pageerror", error => errors.push(error.message));
      const origin = "https://perry.invalid";
      const wasm = name.split("/").pop() + ".wasm";
      const assets = new Map(["index.html", "perry-host.js", wasm].map(
        file => [origin + "/" + file, join(root, name, file)]
      ));
      await page.route("**/*", route => {
        const path = assets.get(route.request().url());
        if (!path) return route.abort();
        if (name === "styling/counter_card" && route.request().resourceType() === "document") {
          return route.fulfill({ path, headers: { "Content-Security-Policy": "style-src 'self'" } });
        }
        return route.fulfill({ path });
      });
      await page.goto(origin + "/index.html");
      await verify(page);
      assert.deepEqual(errors, []);
      await page.close();
      console.log(engine.name() + ": " + name);
    }
  } finally {
    await browser.close();
  }
}

async function main() {
  const compiler = resolve(process.env.PERRY_BIN || join(__dirname, "../target/release/perry"));
  const root = mkdtempSync(join(tmpdir(), "perry-styles-"));
  try {
    const disabled = join(root, "disabled.ts");
    writeFileSync(disabled, `
import { App, Button, VStack } from "perry/ui";
App({ title: "Disabled", width: 320, height: 240, body: VStack(8, [
  Button("Disabled", () => { console.log("unexpected"); }, { enabled: false }),
  Button("Report", () => { console.log("reported"); }, { enabled: true }),
]) });
`);
    for (const name of Object.keys(examples)) {
      const source = name === "disabled" ? disabled : join(__dirname, "../docs/examples/ui", name + ".ts");
      execFileSync(compiler, ["compile", "--no-cache", source, "--target", "web-runtime",
        "-o", join(root, name)], { cwd: root, timeout: 120000, stdio: "inherit" });
    }
    await check(chromium, root);
    await check(webkit, root);
  } finally {
    rmSync(root, { recursive: true, force: true });
  }
}

main().catch(error => {
  console.error(error);
  process.exitCode = 1;
});
