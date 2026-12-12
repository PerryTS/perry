// Inline after ui_dom.js in the loader's scope. Unlike the legacy bridge, the
// host only receives callable functions from the guest callback resolver.
function callWasmClosure(callback) {
  return callback();
}

function createWebDomImports({ getMemory, resolveCallback, onRun }) {
  const decoder = new TextDecoder("utf-8", { ignoreBOM: true });
  // Inline flex on stacks overrides the browser's default [hidden] rule.
  const style = document.createElement("style");
  style.textContent = "#perry-root[hidden], #perry-root [hidden] { display: none !important; }";
  document.head.appendChild(style);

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
  // pointers and Widget handles. Native lowering expands App and VStack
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
      if (element) element.hidden = hidden !== 0n;
    },
    perry_ui_widget_add_child(parent, child) {
      perry_ui_widget_add_child(Number(parent), Number(child));
    },
    perry_ui_vstack_create(spacing) {
      return BigInt(perry_ui_vstack_create(spacing));
    },
    // The guest retains the closure and forwards only an opaque i32 ID.
    perry_web_button_create(label, callbackId) {
      const text = readString(label);
      const invoke = resolveCallback(callbackId);
      if (typeof invoke !== "function") throw new TypeError("Expected a callable Button handler");
      return BigInt(perry_ui_button_create(text, invoke));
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
