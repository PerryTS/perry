// Shared by the legacy runtime and web-dom.js. Each section replaces the
// matching marker in wasm_runtime.js, preserving initialization order.
// @dom handles
const uiHandles = new Map();   // handle_id -> DOM element or state object
// @dom next-handle
let uiNextHandle = 1;
// @dom allocation
function uiAlloc(el) {
  const h = uiNextHandle++;
  uiHandles.set(h, el);
  return h;
}
function uiGet(h) { return uiHandles.get(h); }

// @dom root
// CSS Reset for UI. A constructed sheet, which a `style-src 'self'` policy allows.
// `:where` gives the full-window layout no specificity, so the page's own CSS replaces it.
(function() {
  const s = new CSSStyleSheet();
  s.replaceSync(`
*, *::before, *::after { box-sizing: border-box; margin: 0; padding: 0; }
:where(html, body) { width: 100vw; height: 100vh; overflow: hidden; }
html, body { font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, Helvetica, Arial, sans-serif; }
#perry-root { display: flex; flex-direction: column; width: 100%; flex: 1 1 0%; min-height: 0; }
:where(#perry-root) { overflow: hidden; }
button { cursor: pointer; padding: 6px 16px; border: 1px solid #ccc; border-radius: 6px; background: transparent; font: inherit; color: inherit; }
button:hover { opacity: 0.85; }
button:active { opacity: 0.7; }
input[type="text"], input[type="tel"], input[type="email"], input[type="number"], input[type="url"], input[type="search"], input[type="password"], select, textarea { padding: 6px 10px; border: 1px solid #ccc; border-radius: 6px; font: inherit; }
input[type="range"] { width: 100%; }
hr { border: none; border-top: 1px solid #ddd; margin: 4px 0; }
fieldset { border: 1px solid #ddd; border-radius: 8px; padding: 12px; }
legend { font-weight: 600; padding: 0 6px; }
details::details-content { display: flex; flex-direction: column; gap: inherit; }
progress { width: 100%; }
  `);
  document.adoptedStyleSheets.push(s);
})();

function uiGetRoot() {
  let r = document.getElementById("perry-root");
  if (!r) { r = document.createElement("div"); r.id = "perry-root"; document.body.appendChild(r); }
  return r;
}

// @dom containers
function perry_ui_app_create(titleOrOpts, _width, _height) {
  let title = "Perry App", bodyH;
  if (typeof titleOrOpts === "object" && titleOrOpts !== null) {
    title = titleOrOpts.title || title;
    bodyH = titleOrOpts.body;
  } else { title = titleOrOpts || title; }
  document.title = title;
  // The browser window is the app's window: `width` and `height` are a native
  // window's initial size, and the user resizes that window, so the root fills
  // the viewport instead of drawing a fixed-size box inside it.
  const root = uiGetRoot();
  root.style.width = "100%"; root.style.height = "100%";
  const h = uiAlloc(root);
  if (bodyH !== undefined) { const bodyEl = uiGet(bodyH); if (bodyEl) root.appendChild(bodyEl); }
  return h;
}
function perry_ui_vstack_create(spacing, children) {
  const el = document.createElement("div");
  el.style.display = "flex"; el.style.flexDirection = "column";
  if (spacing) el.style.gap = spacing + "px";
  // A stack starts from its content's size, as a native one does; a sibling with a
  // low hugging priority takes the free space (widgetSetHugging).
  el.style.flex = "1 1 auto"; el.style.minHeight = "0"; el.style.overflow = "auto";
  el._perryStack = true;
  const h = uiAlloc(el);
  if (Array.isArray(children)) { for (var i = 0; i < children.length; i++) { var c = uiGet(children[i]); if (c) { el.appendChild(c); uiStackItem(el, c); } } }
  return h;
}
function perry_ui_hstack_create(spacing, children) {
  const el = document.createElement("div");
  el.style.display = "flex"; el.style.flexDirection = "row"; el.style.alignItems = "center";
  if (spacing) el.style.gap = spacing + "px";
  el._perryStack = true;
  const h = uiAlloc(el);
  if (Array.isArray(children)) { for (var i = 0; i < children.length; i++) { var c = uiGet(children[i]); if (c) { el.appendChild(c); uiStackItem(el, c); } } }
  return h;
}
// @dom controls
function perry_ui_text_create(text, id) {
  const el = document.createElement("span");
  el.textContent = (text !== undefined && text !== null) ? String(text) : "";
  const h = uiAlloc(el);
  // Issue #1392 — 2-arg `Text(content, id)` form. The state_desugar pass
  // emits `count.text()` as `Text("<initial>", "__state_N")`; the id string
  // is reused as the keyed-state key, so registering the widget here lets
  // `setText(id, …)` and `__state_set("__state_N", …)` find and re-render it.
  if (typeof id === "string" && id.length > 0) uiTextRegister(h, id);
  return h;
}
function perry_ui_button_create(label, callback) {
  const el = document.createElement("button");
  el.textContent = (typeof label === 'string') ? label : String(label ?? "");
  el._perryCallback = callback;
  el.addEventListener("click", () => { if (el._perryCallback !== undefined) callWasmClosure(el._perryCallback); });
  return uiAlloc(el);
}
function perry_ui_textfield_create(placeholder, callback) {
  const el = document.createElement("input"); el.type = "text";
  el.placeholder = placeholder || "";
  el._perryCallback = callback;
  el.addEventListener("input", () => {
    if (el._perryCallback !== undefined) callWasmClosure(el._perryCallback, el.value);
  });
  return uiAlloc(el);
}
// @dom typed-controls
function perry_ui_toggle_create(label, callback) {
  const wrap = document.createElement("label");
  wrap.style.display = "flex"; wrap.style.alignItems = "center"; wrap.style.gap = "8px";
  const inp = document.createElement("input"); inp.type = "checkbox";
  wrap.appendChild(inp);
  if (label) { const sp = document.createElement("span"); sp.textContent = label; wrap.appendChild(sp); }
  wrap._perryCallback = callback;
  wrap._inp = inp;
  // `Toggle(label, onChange: (value: boolean) => void)`: the callback receives the
  // boolean itself, so `value === true` holds there.
  inp.addEventListener("change", () => {
    if (wrap._perryCallback !== undefined) callWasmClosure(wrap._perryCallback, inp.checked);
  });
  return uiAlloc(wrap);
}
function perry_ui_slider_create(min, max, callback) {
  // Codegen emits 3-arg Slider(min, max, onChange); default initial=min
  const el = document.createElement("input"); el.type = "range";
  el.min = min || 0; el.max = max || 100; el.value = el.min; el.step = "any";
  el._perryCallback = callback;
  el.addEventListener("input", () => {
    if (el._perryCallback !== undefined) callWasmClosure(el._perryCallback, parseFloat(el.value));
  });
  return uiAlloc(el);
}
// @dom spacer
function perry_ui_spacer_create() {
  const el = document.createElement("div"); el.style.flex = "1 1 0%"; return uiAlloc(el);
}
// @dom divider
function perry_ui_divider_create() { return uiAlloc(document.createElement("hr")); }
// @dom children
function perry_ui_widget_add_child(parentH, childH) {
  const p = uiGet(parentH), c = uiGet(childH);
  if (p && c) { p.appendChild(c); uiStackItem(p, c); }
}
// Sizes `child` along `stack`'s main axis as the stack's distribution says
// (stackSetDistribution): equal shares for FillEqually, shares by content for
// FillProportionally. Under Fill, the default, a row gives its free width to a
// child stack that has no hugging priority of its own, since a native stack view
// hugs its content at low priority; widgetSetHugging decides for everything else.
function uiStackItem(stack, child) {
  if (!stack._perryStack) return;
  const row = stack.style.flexDirection === "row";
  const distribution = stack._perryDistribution;
  if (distribution === 1 || distribution === 2) {
    child.style.flex = distribution === 1 ? "1 1 0%" : "1 1 auto";
  } else if (row && child._perryStack && child._perryHugging === undefined) {
    // Weight 1 on top of its content: a sibling with a low hugging priority of its
    // own (weight 250 - priority) takes nearly all the free width, as it would natively.
    child.style.flex = "1 1 auto";
  } else return;
  if (row) child.style.minWidth = "0"; else child.style.minHeight = "0";
}
// @dom colors-and-size
function perry_ui_set_background(h, r, g, b, a) {
  const el = uiGet(h); if (el) el.style.backgroundColor = `rgba(${r*255|0},${g*255|0},${b*255|0},${a})`;
}
function perry_ui_set_foreground(h, r, g, b, a) {
  const el = uiGet(h); if (el) el.style.color = `rgba(${r*255|0},${g*255|0},${b*255|0},${a})`;
}
function perry_ui_set_font_size(h, size) { const el = uiGet(h); if (el) el.style.fontSize = size + "px"; }
// @dom typography
// `textSetFontWeight(widget, size, weight)` sets the size and the weight together.
// The weight is Apple's `systemFont(ofSize:weight:)` scale, which macOS uses as is:
// regular 0, medium 0.23, semibold 0.3, bold 0.4, heavy 0.56, black 0.62, and the
// light weights below 0. It is not linear, so CSS weights come from its named points.
const __appleFontWeights = [[-0.8, 100], [-0.6, 200], [-0.4, 300], [0, 400], [0.23, 500], [0.3, 600], [0.4, 700], [0.56, 800], [0.62, 900]];
function uiCssFontWeight(weight) {
  const w = Number(weight) || 0;
  const points = __appleFontWeights;
  if (w <= points[0][0]) return points[0][1];
  for (let i = 1; i < points.length; i++) {
    const [x1, y1] = points[i];
    if (w <= x1) {
      const [x0, y0] = points[i - 1];
      return __Math.round((y0 + (y1 - y0) * (w - x0) / (x1 - x0)) / 100) * 100;
    }
  }
  return 900;
}
function perry_ui_text_set_font_weight(h, size, weight) {
  const el = uiGet(h); if (!el) return;
  el.style.fontSize = size + "px";
  el.style.fontWeight = String(uiCssFontWeight(weight));
}
function perry_ui_set_font_family(h, family) { const el = uiGet(h); if (el) el.style.fontFamily = family; }
function perry_ui_set_padding(h, top, left, bottom, right) {
  const el = uiGet(h); if (!el) return;
  if (left === undefined) left = bottom = right = top;
  el.style.padding = `${top}px ${right}px ${bottom}px ${left}px`;
}
// @dom corner-radius
function perry_ui_set_corner_radius(h, radius) { const el = uiGet(h); if (el) el.style.borderRadius = radius + "px"; }
// @dom border
// Joint border state for the Apple-style split setters
// (`widgetSetBorderColor` / `widgetSetBorderWidth`). CSS won't render a
// border unless style + color + width are all set in the same rule, so
// we cache (color, width) per handle and re-apply `el.style.border` on
// every change. Defaults match CALayer-ish behavior: missing color =
// black, missing width = 1px. Issue #185 Phase B closure.
const __perryBorderState = new Map();
function __perry_apply_border(h) {
  const el = uiGet(h);
  if (!el) return;
  const s = __perryBorderState.get(h) || {};
  const color = s.color || [0, 0, 0, 1];
  const width = s.width != null ? s.width : 1;
  const [r, g, b, a] = color;
  el.style.border = `${width}px solid rgba(${r*255|0},${g*255|0},${b*255|0},${a})`;
}
function perry_ui_widget_set_border_color(h, r, g, b, a) {
  const s = __perryBorderState.get(h) || {};
  s.color = [r, g, b, a];
  __perryBorderState.set(h, s);
  __perry_apply_border(h);
}
function perry_ui_widget_set_border_width(h, width) {
  const s = __perryBorderState.get(h) || {};
  s.width = width;
  __perryBorderState.set(h, s);
  __perry_apply_border(h);
}
// @dom shadow
// Drop shadow (issue #185 Phase B closure 2). Same arg shape as the
// Apple CALayer twin — `(r,g,b,a)` is shadow color, `blur` is shadow
// radius, `(offsetX, offsetY)` is shadow offset (positive y = downward,
// matching CALayer + native HTML semantics).
function perry_ui_widget_set_shadow(h, r, g, b, a, blur, offsetX, offsetY) {
  const el = uiGet(h);
  if (!el) return;
  el.style.boxShadow = `${offsetX}px ${offsetY}px ${blur}px rgba(${r*255|0},${g*255|0},${b*255|0},${a})`;
}
// @dom widget-state
function perry_ui_set_opacity(h, opacity) { const el = uiGet(h); if (el) el.style.opacity = opacity; }
function perry_ui_set_enabled(h, enabled) {
  // On a Toggle the checkbox is the control: disabling its wrapper leaves the keyboard working.
  const el = uiGet(h); if (el) { (el._inp || el).disabled = !enabled; el.style.pointerEvents = enabled ? "" : "none"; el.style.opacity = enabled ? "" : "0.5"; }
}
function perry_ui_set_tooltip(h, text) { const el = uiGet(h); if (el) el.title = text || ""; }
// @dom max-width
function perry_ui_widget_set_max_width(h, maxWidth) {
    if (!Number.isFinite(maxWidth) || maxWidth < 0) return;
    const el = uiGet(h);
    if (!el) return;
    el.style.boxSizing = "border-box";
    el.style.width = "100%";
    el.style.minWidth = "0";
    el.style.maxWidth = maxWidth + "px";
    el.style.flexShrink = "1";
    el.style.marginLeft = "auto";
    el.style.marginRight = "auto";
}
// @dom edge-insets
function perry_ui_widget_set_edge_insets(h, top, left, bottom, right) {
  perry_ui_set_padding(h, top, left, bottom, right);
}
// @dom text-ids
const uiTextIds = new Map();      // text id  -> [widget handle, ...]
// @dom register-text
function uiTextRegister(handle, id) {
  let list = uiTextIds.get(id);
  if (!list) { list = []; uiTextIds.set(id, list); }
  list.push(handle);
}
// @dom update-text
function perry_ui_text_set_string(h, text) { const el = uiGet(h); if (el) el.textContent = String(text ?? ""); }
// @dom text-color
function perry_ui_text_set_color(h, r, g, b, a) { perry_ui_set_foreground(h, r, g, b, a); }
// @dom lifecycle
function perry_ui_app_run() { /* In browser, app is already running */ }
function perry_ui_app_set_body(appH, rootH) {
  const app = uiGet(appH), root = uiGet(rootH);
  if (app && root) { app.innerHTML = ""; app.appendChild(root); }
}
