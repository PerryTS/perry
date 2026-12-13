// Exercises the DOM import seam without building a compiler or emulating guest State.
const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const { chromium, webkit } = require("playwright-core");

const source = path => readFileSync(join(__dirname, "..", "crates", path), "utf8");

async function assertRow(page) {
  const row = page.locator("#perry-root > div");
  async function measure(width) {
    await page.setViewportSize({ width, height: 300 });
    const layout = await row.evaluate(el => {
      const [label, spacer, button] = Array.from(el.children, child => child.getBoundingClientRect());
      return {
        order: Array.from(el.children, child => child.tagName),
        gaps: [spacer.left - label.right, button.left - spacer.right],
        space: spacer.width,
      };
    });
    assert.deepEqual(layout.order, ["SPAN", "DIV", "BUTTON"]);
    assert.deepEqual(layout.gaps.map(Math.round), [12, 12]);
    assert.ok(layout.space > 0);
    return layout.space;
  }
  const narrow = await measure(400);
  const wide = await measure(600);
  assert.equal(Math.round(wide - narrow), 200);
}

async function check(engine, horizontal) {
  const browser = await engine.launch();
  try {
    const page = await browser.newPage({ offline: true });
    const errors = [];
    page.on("pageerror", error => errors.push(error.message));
    await page.addScriptTag({ content: [
      source("perry-codegen-wasm/src/ui_dom.js"),
      source("perry/src/commands/compile/run_pipeline/web-dom.js"),
    ].join("\n") });
    await page.evaluate(horizontal => {
      const memory = new WebAssembly.Memory({ initial: 1 });
      // StringHeader.byte_len is a byte count, not the JS string length.
      function put(address, text) {
        const bytes = new TextEncoder().encode(text);
        new DataView(memory.buffer).setUint32(address + 4, bytes.length, true);
        new Uint8Array(memory.buffer, address + 20).set(bytes);
        return BigInt(address);
      }

      // Rust passes UTF-8 slices and allocates its node IDs from 2^30.
      function slice(address, text) {
        const bytes = new TextEncoder().encode(text);
        new Uint8Array(memory.buffer, address, bytes.length).set(bytes);
        return [address, bytes.length];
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
      ui.perry_ui_text_set_font_weight(label, 22, 0.4);
      ui.perry_ui_text_set_font_family(label, put(256, "Ménlo"));
      ui.perry_ui_text_set_color(label, 1, 0.5, 0, 0.5);
      ui.perry_ui_widget_set_edge_insets(label, 1, 2, 3, 4);
      const node = 2 ** 30;
      ui.perry_dom_create(node, ...slice(128, "button"));
      ui.perry_dom_set_text(node, ...slice(136, "Increment"));
      ui.perry_dom_listen(node, 0, 17);
      const button = BigInt(node);
      const stack = horizontal ? ui.perry_ui_hstack_create(12) : ui.perry_ui_vstack_create(16);
      const handles = [stack, label, button];
      ui.perry_ui_widget_add_child(stack, label);
      if (horizontal) {
        const spacer = ui.perry_ui_spacer_create();
        handles.push(spacer);
        ui.perry_ui_widget_add_child(stack, spacer);
      }
      ui.perry_ui_widget_add_child(stack, button);
      const app = ui.perry_ui_app_create(put(192, "Counter 🐟"), 400, 300);
      ui.perry_ui_app_set_body(app, stack);
      ui.perry_ui_app_run(app);
      if (![app, ...handles].every(h => typeof h === "bigint" && h > 0n)) {
        throw new Error("Expected i64 widget handles");
      }
    }, horizontal);

    assert.equal(await page.title(), "Counter 🐟");
    assert.equal(await page.locator("body").getAttribute("data-running"), "yes");
    const stack = page.locator("#perry-root > div");
    if (horizontal) await assertRow(page);
    else assert.deepEqual(await stack.evaluate(el => [el.style.flexDirection, el.style.gap]), ["column", "16px"]);
    const label = stack.locator("span");
    assert.equal(await label.innerText(), "Count: 0");
    await stack.getByRole("button", { name: "Increment" }).click();
    assert.deepEqual(errors, []);
    assert.equal(await label.innerText(), "Count: 1");
    assert.deepEqual(await label.evaluate(el => {
      const css = getComputedStyle(el);
      return [css.fontSize, css.fontWeight, css.fontFamily, css.color, css.padding];
    }), ["22px", "700", "Ménlo", "rgba(255, 127, 0, 0.5)", "1px 4px 3px 2px"]);
    // A null callback ID fails in the real session resolver, before any element exists.
    const failures = await page.evaluate(session => {
      const { env } = new Function("getGuest", session)(() => null);
      const before = uiHandles.size;
      const messages = [
        () => env.perry_dom_listen(2 ** 30, 0, 0),
        () => env.perry_web_toggle_create(0n, 0),
        () => env.perry_web_slider_create(0, 1, 0),
      ].map(create => { try { create(); } catch (error) { return error.message; } });
      return { messages, created: uiHandles.size - before };
    }, source("perry/src/commands/compile/run_pipeline/dom-session.js"));
    assert.deepEqual(failures, {
      messages: ["Button", "Toggle", "Slider"].map(kind => `Cannot retain ${kind} callback`),
      created: 0,
    });
    console.log(engine.name() + (horizontal ? " HStack" : "") + ": Count: 0 → Count: 1");
  } finally {
    await browser.close();
  }
}

async function main() {
  for (const engine of [chromium, webkit]) {
    await check(engine, false);
    await check(engine, true);
  }
}

main().catch(error => {
  console.error(error);
  process.exitCode = 1;
});
