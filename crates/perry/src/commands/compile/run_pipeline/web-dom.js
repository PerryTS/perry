// Inline after ui_dom.js in the loader's scope. Unlike the legacy bridge, the
// host only receives callable functions from the guest callback resolver.
function callWasmClosure(callback, ...args) {
  return callback(...args);
}

function createWebDomImports({ getMemory, resolveCallback, onRun }) {
  const decoder = new TextDecoder("utf-8", { ignoreBOM: true });
  // Stacks set display:flex inline. Preserve it without requiring a stylesheet.
  const hiddenDisplays = new WeakMap();

  function readString(pointer) {
    if (!pointer) return "";
    // perry-runtime's StringHeader pins byte_len at +4 and the payload at
    // +20. Copy now: growth can detach the buffer and GC can move the string.
    const address = Number(pointer);
    const buffer = getMemory().buffer;
    const length = new DataView(buffer).getUint32(address + 4, true);
    return decoder.decode(new Uint8Array(buffer, address + 20, length));
  }

  // perry-dispatch's Text, textSetString and widgetAddChild take raw Str
  // pointers and Widget handles. Native lowering expands App and stacks
  // into positional calls, not the legacy options/children forms.
  return {
    __proto__: null,
    perry_ui_text_create(text) {
      return BigInt(perry_ui_text_create(readString(text)));
    },
    perry_ui_text_set_string(widget, text) {
      perry_ui_text_set_string(Number(widget), readString(text));
    },
    perry_ui_set_widget_hidden(widget, hidden) {
      const element = uiGet(Number(widget));
      if (!element) return;
      element.hidden = hidden !== 0n;
      const style = element.style;
      if (element.hidden) {
        if (!hiddenDisplays.has(element)) {
          hiddenDisplays.set(element, [style.display, style.getPropertyPriority("display")]);
        }
        style.setProperty("display", "none", "important");
      } else if (hiddenDisplays.has(element)) {
        const [display, priority] = hiddenDisplays.get(element);
        style.setProperty("display", display, priority);
        hiddenDisplays.delete(element);
      }
    },
    perry_ui_widget_add_child(parent, child) {
      perry_ui_widget_add_child(Number(parent), Number(child));
    },
    perry_ui_vstack_create(spacing) {
      return BigInt(perry_ui_vstack_create(spacing));
    },
    perry_ui_hstack_create(spacing) {
      return BigInt(perry_ui_hstack_create(spacing));
    },
    perry_ui_spacer_create() {
      return BigInt(perry_ui_spacer_create());
    },
    // The guest retains the closure and forwards only an opaque i32 ID.
    perry_web_button_create(label, callbackId) {
      const text = readString(label);
      const invoke = resolveCallback(callbackId);
      if (typeof invoke !== "function") throw new TypeError("Expected a callable Button handler");
      return BigInt(perry_ui_button_create(text, invoke));
    },
    perry_web_toggle_create(label, callbackId) {
      return BigInt(perry_ui_toggle_create(readString(label), resolveCallback(callbackId, "Toggle")));
    },
    perry_web_slider_create(min, max, callbackId) {
      // The shared helper defaults a falsy maximum to 100. Preserve an explicit zero.
      return BigInt(perry_ui_slider_create(min, String(max), resolveCallback(callbackId, "Slider")));
    },
    perry_ui_app_create(title, width, height) {
      return BigInt(perry_ui_app_create(readString(title), width, height));
    },
    perry_ui_app_set_body(app, root) {
      perry_ui_app_set_body(Number(app), Number(root));
    },
    perry_ui_app_run(app) {
      perry_ui_app_run();
      onRun(app);
    },
  };
}
