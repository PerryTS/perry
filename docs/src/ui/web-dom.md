# Counter DOM adapter

From the repository root, build and serve the example:

```sh
perry compile docs/examples/ui/counter.ts --target web-runtime -o counter/
python3 -m http.server 8000 --bind 127.0.0.1 --directory counter
```

In a browser with JSPI, open `http://127.0.0.1:8000/` and click **Increment**.
The TypeScript callback updates [guest State](web-state.md) and its listener
sets the label. The browser does not implement a second state store.
The supported subset is deliberately small: other UI imports can fail at link time.
Rebuilding the same entry point in the same directory can add or remove UI.
The compiler switches between its two generated hosts, but refuses to replace
a modified host. Use an empty directory if the filesystem lacks atomic exchange.

The legacy HTML backend and web-runtime use the same DOM functions for
App, VStack, HStack, Spacer, Divider and Text. web-runtime builds Button in
Rust from [DOM primitives](#dom-primitives). For a horizontal counter,
import `HStack` and `Spacer` from `perry/ui` and replace the example's body:

```typescript,no-test
body: HStack(12, [
    Text(`Count: ${count.value}`),
    Spacer(),
    Button("Increment", () => count.set(count.value + 1)),
]),
```

The spacer takes the row's remaining width, with a 12 px gap on each side.

For a styled counter, compile `docs/examples/ui/styling/counter_card.ts`
with the same command and a fresh output directory. The adapter supports:

- `textSetFontSize`, `textSetFontFamily`, `textSetFontWeight` and `textSetColor`.
  Font weight takes both the size and the native weight (0.4 maps to CSS 700).
- `setPadding` (one value or top, left, bottom, right), `setCornerRadius`,
  `widgetSetBackgroundColor` and `widgetSetShadow`. The same setters handle
  these styles in stack literals.
- `widgetSetBorderColor`, `widgetSetBorderWidth`, `widgetSetOpacity`,
  `widgetSetEnabled` and `widgetSetTooltip`. Enabling a widget clears an opacity
  set before it, as in the legacy web backend.
- `widgetSetMaxWidth`, which centers the widget and includes padding in its
  width limit. See `docs/examples/ui/layout/max-width.ts`.

The shared source is
`crates/perry-codegen-wasm/src/ui_dom.js`. Each `// @dom` section occupies the
matching slot in `wasm_runtime.js` before minification. Keep the two sets of
markers in the same order. The legacy `__perryUiDispatch` table and
`callWasmClosure` still handle legacy values.

For web-runtime, load `UI_DOM_JS` and `web-dom.js` in the same browser scope.
`createWebDomImports({ getMemory, resolveCallback, onRun })` returns the DOM
functions for the Wasm `env` namespace, not a complete import object.

- `getMemory()` supplies the current instance's WebAssembly memory. Text,
  titles and font families are copied from guest strings during each call.
  No view is cached across memory growth.
- `resolveCallback(id)` returns a zero-argument host function for an opaque
  i32 ID. The guest retains the closure before listening on a node with that ID.
  The host owns invocation and release; the element stores only the function,
  never a boxed guest value. A removed subtree releases its buttons unless they
  are reattached before the observer runs. Unrelated removals do not affect
  buttons waiting to be mounted.
- `onRun(app)` receives the i64 app handle when the guest runs the app.
  The loader owns event-loop handoff.

Widget handles cross the boundary as i64 (JavaScript BigInt). The adapter
follows `perry-dispatch` for `Text`, `textSetString` and `widgetAddChild`.
Native lowering sends the stack spacing, individual children and app body
separately. Rust owns State and sends updated text through
`perry_ui_text_set_string`; the DOM does not evaluate bindings.

## DOM primitives

web-runtime writes its Rust widgets to the DOM through imports that return
nothing:

| Import | Effect |
|---|---|
| `perry_dom_create(node, tag)` | Creates a detached element. |
| `perry_dom_set_text(node, text)` | Replaces the element's text content. |
| `perry_dom_listen(node, kind, listener)` | Calls callback ID `listener` on an event. Kind 0 is a click; ID 0 fails. |

`node`, `kind` and `listener` are i32. `tag` and `text` are each a `(ptr, len)`
pair naming UTF-8 bytes in guest memory, copied during the call. Rust allocates
node IDs from 2^30 and the host stores the element in the `ui_dom.js` handle
table, so the shared style and child functions accept these widgets too.

Widget behavior is in `crates/perry-runtime/src/web_ui/mod.rs`, written against
the small `Host` interface. Tag names, node IDs and the imports are in
`web_ui/dom.rs`, the web implementation of that interface.

With `playwright-core` on Node's module path and Chromium and WebKit
installed, run `node scripts/web_dom_smoke.cjs`. It clicks Increment in
offline browser contexts and checks the label changes after memory growth.
This tests the import seam, not guest State, GC or the compiler.
`node scripts/web_runtime_counter.cjs` compiles the real counter with
`PERRY_BIN` (default: `target/release/perry`) and exercises guest callbacks in both browsers.
`node scripts/web_runtime_layout.cjs` compiles nested stacks and checks
child order, zero and nonzero gaps, equal spacer growth and the guest callback.
`node scripts/web_runtime_styles.cjs` compiles nine unmodified examples and checks
divider placement, responsive width, dynamic colors before and after clicks,
computed styles and counter interactions.
