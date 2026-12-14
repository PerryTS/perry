// Inline after ui_dom.js in the loader's scope. Unlike the legacy bridge, the
// host only receives callable functions from the guest callback resolver:
// resolveCallback(id, kind) throws for ID 0, and `kind` only names the widget
// in that error. A text callback also has pending(): an edit is still queued.
// Its `accepted` is the last value the field and the guest agreed on.
function callWasmClosure(callback, ...args) {
  return callback(...args);
}

// The shared font-weight conversion uses the legacy runtime's Math alias.
const __Math = Math;

function createWebDomImports({ getMemory, resolveCallback, reserveInput, onRun }) {
  const decoder = new TextDecoder("utf-8", { ignoreBOM: true });
  // Stacks set display:flex inline. Preserve it without requiring a stylesheet.
  const hiddenDisplays = new WeakMap();

  // One toast at a time, queued, three seconds each.
  const toasts = [];
  let toast, toasting = false;
  function showToast(message) {
    toasts.push(message);
    if (toasting) return;
    toasting = true;
    const drain = () => {
      const next = toasts.shift();
      if (next === undefined) { toasting = false; return; }
      if (!toast) {
        toast = document.createElement("div");
        toast.setAttribute("data-perry-toast", "");
        toast.style.cssText =
          "position:fixed;left:50%;bottom:32px;transform:translateX(-50%);" +
          "background:rgba(28,28,30,0.92);color:#fff;padding:10px 18px;" +
          "border-radius:18px;font:14px -apple-system,system-ui,Segoe UI,Roboto,sans-serif;" +
          "max-width:80vw;box-shadow:0 6px 24px rgba(0,0,0,0.25);" +
          "opacity:0;transition:opacity .18s ease;pointer-events:none;z-index:2147483647;";
        document.body.appendChild(toast);
      }
      toast.textContent = next;
      requestAnimationFrame(() => { toast.style.opacity = "1"; });
      setTimeout(() => {
        toast.style.opacity = "0";
        setTimeout(drain, 200);
      }, 3000);
    };
    drain();
  }

  // perry_dom_listen's kinds: the DOM event, the widget an error names, the payload.
  const listenerKinds = [
    ["click", "Button", () => []],
    ["input", "TextInput", element => [element.value]],
    ["change", "Picker", element => [element.selectedIndex]],
  ];

  function readString(pointer) {
    if (!pointer) return "";
    // perry-runtime's StringHeader pins byte_len at +4 and the payload at
    // +20. Copy now: growth can detach the buffer and GC can move the string.
    const address = Number(pointer);
    const buffer = getMemory().buffer;
    const length = new DataView(buffer).getUint32(address + 4, true);
    return decoder.decode(new Uint8Array(buffer, address + 20, length));
  }

  // A Rust (ptr, len) UTF-8 slice, valid only during the import.
  function readSlice(pointer, length) {
    return decoder.decode(new Uint8Array(getMemory().buffer, pointer >>> 0, length >>> 0));
  }

  // The widgets added to `element`: a section's legend or a disclosure's summary is its title.
  const children = element => Array.from(element.children).filter(
    child => child.tagName !== "LEGEND" && child.tagName !== "SUMMARY");

  // What appending to `parent` also does: stack sizing, and one grid cell in a ZStack.
  function adopt(parent, child) {
    uiStackItem(parent, child);
    // Not a stylesheet: a Content-Security-Policy can refuse one.
    if (parent.dataset.perryZstack !== undefined) child.style.setProperty("grid-area", "1 / 1");
  }

  function addChild(parent, child) {
    perry_ui_widget_add_child(parent, child);
    const stack = uiGet(parent), element = uiGet(child);
    if (stack && element) adopt(stack, element);
  }

  const appleKeys = /Mac|iP/.test(globalThis.navigator?.platform ?? "");

  function listen(listener, widget) {
    const invoke = resolveCallback(listener, widget);
    if (typeof invoke !== "function") throw new TypeError("Expected a callable handler");
    return invoke;
  }

  // Lends `text` to the guest's input buffer and returns its length, or -1.
  function lend(text) {
    const bytes = new TextEncoder().encode(text);
    const at = reserveInput(bytes.length) >>> 0;
    if (!at) return -1;
    new Uint8Array(getMemory().buffer, at, bytes.length).set(bytes);
    return bytes.length;
  }

  // A browser asks the user before a page reads the clipboard, so a read with
  // neither a gesture nor a grant would hold the program on that prompt.
  async function readClipboard() {
    try {
      if (!navigator.userActivation?.isActive
          && (await navigator.permissions.query({ name: "clipboard-read" })).state !== "granted") return -1;
      const text = await navigator.clipboard.readText();
      return text ? lend(text) : -1;
    } catch {
      return -1;
    }
  }

  // perry_dom_on's events, in the order of the Rust host's `On`.
  const domEvents = [
    (element, invoke) => element.addEventListener("dblclick", () => invoke()),
    (element, invoke) => {
      element.addEventListener("mouseenter", () => invoke(1));
      element.addEventListener("mouseleave", () => invoke(0));
    },
    (element, invoke) => element.addEventListener("keydown", event => {
      if (event.key === "Enter" && !event.isComposing) invoke();
    }),
    (element, invoke) => element.addEventListener("focus", () => invoke()),
    // A Toggle's checkbox is the control; its wrapper would hear each click twice.
    (element, invoke) => {
      (element._inp || element).addEventListener("click", () => invoke());
      if (element._inp || element.tagName === "BUTTON") return;
      element.style.cursor = "pointer";
      if (!element.hasAttribute("tabindex")) element.tabIndex = 0;
      if (!element.hasAttribute("role")) element.setAttribute("role", "button");
      element.addEventListener("keydown", event => {
        if (event.target !== element || (event.key !== "Enter" && event.key !== " ")) return;
        event.preventDefault();
        invoke();
      });
    },
  ];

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
    perry_ui_text_set_color(widget, r, g, b, a) {
      perry_ui_text_set_color(Number(widget), r, g, b, a);
    },
    perry_ui_text_set_font_family(widget, family) {
      perry_ui_set_font_family(Number(widget), readString(family));
    },
    perry_ui_text_set_font_size(widget, size) {
      perry_ui_set_font_size(Number(widget), size);
    },
    perry_ui_text_set_font_weight(widget, size, weight) {
      perry_ui_text_set_font_weight(Number(widget), size, weight);
    },
    perry_ui_widget_set_background_color(widget, r, g, b, a) {
      perry_ui_set_background(Number(widget), r, g, b, a);
    },
    perry_ui_widget_set_corner_radius(widget, radius) {
      perry_ui_set_corner_radius(Number(widget), radius);
    },
    perry_ui_widget_set_edge_insets(widget, top, left, bottom, right) {
      perry_ui_widget_set_edge_insets(Number(widget), top, left, bottom, right);
    },
    perry_ui_widget_set_max_width(widget, width) {
      perry_ui_widget_set_max_width(Number(widget), width);
    },
    perry_ui_widget_set_shadow(widget, r, g, b, a, blur, offsetX, offsetY) {
      perry_ui_widget_set_shadow(Number(widget), r, g, b, a, blur, offsetX, offsetY);
    },
    perry_ui_widget_set_border_color(widget, r, g, b, a) {
      perry_ui_widget_set_border_color(Number(widget), r, g, b, a);
    },
    perry_ui_widget_set_border_width(widget, width) {
      perry_ui_widget_set_border_width(Number(widget), width);
    },
    perry_ui_widget_set_opacity(widget, opacity) {
      perry_ui_set_opacity(Number(widget), opacity);
    },
    perry_ui_widget_set_enabled(widget, enabled) {
      // Inline boolean styles carry the unboxed TAG_FALSE payload (3), not integer zero.
      perry_ui_set_enabled(Number(widget), enabled !== 0n && enabled !== 3n);
    },
    perry_ui_widget_set_tooltip(widget, text) {
      perry_ui_set_tooltip(Number(widget), readString(text));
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
      addChild(Number(parent), Number(child));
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
    perry_ui_divider_create() {
      return BigInt(perry_ui_divider_create());
    },
    // Widgets built in Rust live in the same handle table as the `ui_dom.js` ones.
    perry_dom_create(node, tag, length) {
      uiHandles.set(node, document.createElement(readSlice(tag, length)));
    },
    perry_dom_set_text(node, text, length) {
      const element = uiGet(node);
      if (element) element.textContent = readSlice(text, length);
    },
    perry_dom_set_attribute(node, name, nameLength, value, valueLength) {
      const element = uiGet(node);
      // A Toggle's checkbox is its control: a screen reader ignores the wrapper.
      (element?._inp || element)?.setAttribute(readSlice(name, nameLength), readSlice(value, valueLength));
    },
    perry_dom_set_style(node, name, nameLength, value, valueLength) {
      uiGet(node)?.style.setProperty(readSlice(name, nameLength), readSlice(value, valueLength));
    },
    perry_dom_set_property(node, name, length, value) {
      const element = uiGet(node);
      if (element) element[readSlice(name, length)] = value;
    },
    perry_dom_get_property(node, name, length) {
      return Number(uiGet(node)?.[readSlice(name, length)] ?? 0);
    },
    perry_dom_insert(parent, child, index) {
      const stack = uiGet(parent), element = uiGet(child);
      if (!stack || !element) return;
      stack.insertBefore(element, children(stack)[Math.max(0, index)] ?? null);
      adopt(stack, element);
    },
    perry_dom_remove(parent, child) {
      const stack = uiGet(parent), element = uiGet(child);
      if (stack && element && stack.contains(element)) element.remove();
    },
    perry_dom_move(parent, from, to) {
      const stack = uiGet(parent);
      if (!stack) return;
      const items = children(stack);
      if (from < 0 || from >= items.length) return;
      const [item] = items.splice(from, 1);
      item.remove();
      stack.insertBefore(item, items[to] ?? null);
    },
    perry_dom_clear(parent) {
      const element = uiGet(parent);
      if (element) for (const child of children(element)) child.remove();
    },
    perry_dom_restack(node) {
      const stack = uiGet(node);
      if (stack) for (const child of children(stack)) uiStackItem(stack, child);
    },
    perry_dom_push_page(node, page) {
      const stack = uiGet(node), element = uiGet(page);
      if (!stack || !element) return;
      (stack._navStack ??= []).push(Array.from(stack.children));
      stack.replaceChildren(element);
    },
    perry_dom_pop_page(node) {
      const stack = uiGet(node);
      if (stack?._navStack?.length) stack.replaceChildren(...stack._navStack.pop());
    },
    perry_dom_animate(node, name, nameLength, from, fromLength, to, toLength, seconds) {
      const element = uiGet(node);
      if (!element) return;
      const property = readSlice(name, nameLength), target = readSlice(to, toLength);
      const style = element.style;
      style.setProperty(property, style.getPropertyValue(property) || readSlice(from, fromLength));
      style.transition = `${property} ${seconds}s ease`;
      requestAnimationFrame(() => style.setProperty(property, target));
    },
    perry_dom_scroll_into_view(node) {
      uiGet(node)?.scrollIntoView({ behavior: "smooth" });
    },
    perry_dom_toast(text, length) {
      showToast(readSlice(text, length));
    },
    perry_dom_on(node, event, listener) {
      const element = uiGet(node);
      if (element) domEvents[event](element, listen(listener, "Event"));
    },
    perry_dom_on_shortcut(key, length, modifiers, listener) {
      const name = readSlice(key, length).toLowerCase();
      const invoke = listen(listener, "Shortcut");
      const primary = modifiers & 1;
      document.addEventListener("keydown", event => {
        // Exactly these modifiers, as a native menu accelerator matches.
        if (event.key.toLowerCase() !== name
            || event.metaKey !== Boolean(primary && appleKeys)
            || event.ctrlKey !== Boolean(modifiers & 8 || (primary && !appleKeys))
            || event.shiftKey !== Boolean(modifiers & 2)
            || event.altKey !== Boolean(modifiers & 4)) return;
        event.preventDefault();
        invoke();
      });
    },
    perry_dom_on_keys(listener) {
      const invoke = listen(listener, "Key");
      for (const phase of ["down", "up"]) document.addEventListener("key" + phase, event => {
        const modifiers = event.metaKey | event.shiftKey << 1 | event.altKey << 2 | event.ctrlKey << 3;
        invoke(`${phase} ${event.code} ${modifiers} ${Number(event.repeat)}`);
      });
    },
    perry_dom_focus(node, focus) {
      const element = node ? uiGet(node) : document.activeElement;
      if (focus) element?.focus();
      else element?.blur();
    },
    perry_dom_clipboard_write(text, length) {
      navigator.clipboard?.writeText(readSlice(text, length)).catch(() => {});
    },
    // Without JSPI the host refuses to start the program before any import runs.
    perry_dom_clipboard_read: WebAssembly.Suspending
      ? new WebAssembly.Suspending(readClipboard) : () => -1,
    // The guest retains the closure and forwards only an opaque i32 ID.
    perry_dom_listen(node, kind, listener) {
      const listened = listenerKinds[kind];
      if (!listened) throw new Error(`Unknown DOM listener kind ${kind}`);
      const [event, widget, payload] = listened;
      const invoke = resolveCallback(listener, widget);
      if (typeof invoke !== "function") throw new TypeError("Expected a callable handler");
      const element = uiGet(node);
      if (!element) throw new Error(`Unknown DOM node ${node}`);
      element._perryCallback = invoke;
      element.addEventListener(event, () => {
        if (element._perryCallback !== undefined) callWasmClosure(element._perryCallback, ...payload(element));
      });
    },
    perry_web_toggle_create(label, callbackId) {
      return BigInt(perry_ui_toggle_create(readString(label), resolveCallback(callbackId, "Toggle")));
    },
    perry_web_slider_create(min, max, callbackId) {
      // The shared helper defaults a falsy maximum to 100. Preserve an explicit zero.
      return BigInt(perry_ui_slider_create(min, String(max), resolveCallback(callbackId, "Slider")));
    },
    perry_web_textfield_create(placeholder, callbackId) {
      return BigInt(perry_ui_textfield_create(readString(placeholder), resolveCallback(callbackId, "TextField")));
    },
    perry_web_textfield_set_string(widget, text) {
      const element = uiGet(Number(widget));
      // A queued edit is newer than this write and reaches the state when it drains.
      if (!element || element._perryCallback?.pending()) return;
      element.value = readString(text);
      if (element._perryCallback) element._perryCallback.accepted = element.value;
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
