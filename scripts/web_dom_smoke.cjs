// Exercises the DOM import seam without building a compiler or emulating guest State.
const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const { chromium, webkit } = require("playwright-core");

const source = path => readFileSync(join(__dirname, "..", "crates", path), "utf8");

async function check(engine) {
  const browser = await engine.launch();
  try {
    const page = await browser.newPage({ offline: true });
    const errors = [];
    page.on("pageerror", error => errors.push(error.message));
    await page.addScriptTag({ content: [
      source("perry-codegen-wasm/src/ui_dom.js"),
      source("perry/src/commands/compile/run_pipeline/web-dom.js"),
    ].join("\n") });
    await page.evaluate(() => {
      const memory = new WebAssembly.Memory({ initial: 1 });
      // StringHeader.byte_len is a byte count, not the JS string length.
      function put(address, text) {
        const bytes = new TextEncoder().encode(text);
        new DataView(memory.buffer).setUint32(address + 4, bytes.length, true);
        new Uint8Array(memory.buffer, address + 20).set(bytes);
        return BigInt(address);
      }

      const ui = createWebDomImports({
        getMemory: () => memory,
        resolveCallback(handle) {
          if (handle !== 17) throw new Error("Expected an opaque i32 callback ID");
          return () => {
            memory.grow(1);
            ui.perry_ui_text_set_string(label, put(65536, "Count: 1"));
          };
        },
        onRun() { document.body.dataset.running = "yes"; },
      });
      const label = ui.perry_ui_text_create(put(64, "Count: 0"));
      const button = ui.perry_web_button_create(put(128, "Increment"), 17);
      const stack = ui.perry_ui_vstack_create(16);
      ui.perry_ui_widget_add_child(stack, label);
      ui.perry_ui_widget_add_child(stack, button);
      const app = ui.perry_ui_app_create(put(192, "Counter 🐟"), 400, 300);
      ui.perry_ui_app_set_body(app, stack);
      ui.perry_ui_app_run(app);
      if (![app, stack, label, button].every(h => typeof h === "bigint" && h > 0n)) {
        throw new Error("Expected i64 widget handles");
      }
    });

    assert.equal(await page.title(), "Counter 🐟");
    assert.equal(await page.locator("body").getAttribute("data-running"), "yes");
    const stack = page.locator("#perry-root > div");
    assert.deepEqual(await stack.evaluate(el => [el.style.flexDirection, el.style.gap]), ["column", "16px"]);
    const label = stack.locator("span");
    assert.equal(await label.innerText(), "Count: 0");
    await stack.getByRole("button", { name: "Increment" }).click();
    assert.deepEqual(errors, []);
    assert.equal(await label.innerText(), "Count: 1");
    console.log(engine.name() + ": Count: 0 → Count: 1");
  } finally {
    await browser.close();
  }
}

check(chromium).then(() => check(webkit)).catch(error => {
  console.error(error);
  process.exitCode = 1;
});
