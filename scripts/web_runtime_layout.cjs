// Exercise the real Wasm imports and guest callback with nested stacks.
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const { mkdtempSync, rmSync, writeFileSync } = require("node:fs");
const { tmpdir } = require("node:os");
const { join, resolve } = require("node:path");
const { chromium, webkit } = require("playwright-core");

async function assertNestedLayout(page) {
  const column = page.locator("#perry-root > div");
  async function measure(width) {
    await page.setViewportSize({ width, height: 500 });
    const layout = await column.evaluate(stack => {
      const [, row, zero] = stack.children;
      const texts = el => Array.from(el.children, child => child.textContent);
      const boxes = el => Array.from(el.children, child => child.getBoundingClientRect());
      const vertical = boxes(stack);
      const horizontal = boxes(row);
      const [left, right] = boxes(zero);
      return {
        column: texts(stack),
        row: texts(row),
        zero: texts(zero),
        columnGaps: vertical.slice(1).map((box, i) => box.top - vertical[i].bottom),
        rowGaps: horizontal.slice(1).map((box, i) => box.left - horizontal[i].right),
        zeroGap: right.left - left.right,
        widths: [horizontal[1].width, horizontal[3].width],
      };
    });
    assert.deepEqual(layout.column, ["Start", "ATotal: 4Add", "ZeroGap", "End"]);
    assert.deepEqual(layout.row, ["A", "", "Total: 4", "", "Add"]);
    assert.deepEqual(layout.zero, ["Zero", "Gap"]);
    assert.deepEqual(layout.columnGaps.map(Math.round), [7, 7, 7]);
    assert.deepEqual(layout.rowGaps.map(Math.round), [5, 5, 5, 5]);
    assert.ok(Math.abs(layout.zeroGap) < 1);
    const [first, second] = layout.widths;
    assert.ok(first > 0 && second > 0 && Math.abs(first - second) <= 1);
    return layout.widths;
  }
  const narrow = await measure(440);
  const wide = await measure(880);
  assert.deepEqual(wide.map((width, i) => Math.round(width - narrow[i])), [220, 220]);
}

async function check(engine, output) {
  const browser = await engine.launch();
  try {
    const page = await browser.newPage({ serviceWorkers: "block" });
    const errors = [];
    page.on("pageerror", error => errors.push(error.message));
    const origin = "https://perry.invalid";
    const assets = new Map(["index.html", "perry-host.js", "layout.wasm"].map(
      name => [origin + "/" + name, join(output, name)]
    ));
    await page.route("**/*", route => {
      const path = assets.get(route.request().url());
      return path ? route.fulfill({ path }) : route.abort();
    });
    await page.goto(origin + "/index.html");
    const button = page.getByRole("button", { name: "Add" });
    await button.waitFor({ timeout: 10000 });
    await assertNestedLayout(page);
    await button.click();
    await page.getByText("Total: 7", { exact: true }).waitFor({ timeout: 3000 });
    assert.deepEqual(errors, []);
    console.log(engine.name() + ": nested spacers grew equally, Total: 4 → 7");
  } finally {
    await browser.close();
  }
}

async function main() {
  const compiler = resolve(process.env.PERRY_BIN || join(__dirname, "../target/release/perry"));
  const root = mkdtempSync(join(tmpdir(), "perry-layout-"));
  try {
    writeFileSync(join(root, "layout.ts"), `
      import { App, VStack, HStack, Spacer, Text, Button, State } from "perry/ui"
      const count = State(4)
      App({
        title: "Nested", width: 550, height: 400,
        body: VStack(7, [
          Text("Start"),
          HStack(5, [
            Text("A"),
            Spacer(),
            Text(\`Total: \${count.value}\`),
            Spacer(),
            Button("Add", () => count.set(count.value + 3)),
          ]),
          HStack(0, [Text("Zero"), Text("Gap")]),
          Text("End"),
        ]),
      })
    `);
    const output = join(root, "dist");
    execFileSync(compiler, ["compile", "--no-cache", "layout.ts", "--target", "web-runtime",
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
