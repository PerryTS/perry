# UI on `--target web`

From the repository root, build and serve the example:

```sh
perry compile docs/examples/ui/counter.ts --target web -o counter/
python3 -m http.server 8000 --bind 127.0.0.1 --directory counter
```

In a browser with JSPI, open `http://127.0.0.1:8000/` and click **Increment**.
The TypeScript callback updates [guest State](#state-and-listener-lifetime) and its listener
sets the label. The browser does not implement a second state store.
`--target web` builds most of `perry/ui`: the lists below name what it implements.
A call it does not implement fails when the program links, with
`undefined symbol: perry_ui_<name>`, before any page is written. These are not
implemented:

- the widgets `TabBar`, `BottomNavigation`, `TreeView`, `TreeNode`, `Calendar`,
  `Combobox`, `Chart`, `MapView`, `PdfView`, `RichTextEditor`, `AttributedText`,
  `ImageGallery` and `AdBanner`, with their setters and getters;
- the command palette, pull-to-refresh on `ScrollView` and `LazyVStack`, the
  scroll-end callback on `ScrollView`, drag and drop (`widgetSetDrag*`,
  `widgetOnDrop`) and the mouse-down, move and up callbacks;
- `widgetSetRichTooltip`, `textSetTruncationMode`, `buttonSetFontFamily`,
  `textfieldSetSelectionRange`, `textfieldGetSelectionStart`/`End`,
  `textfieldSetNextKeyView`, `onBackPressed`, `pollOpenFile` and the native-handle
  calls `embedNSView` and `bloomViewGet*`.

Rebuilding the same entry point in the same directory can add or remove UI.
The compiler switches between its two generated hosts, but refuses to replace
a modified host. Use an empty directory if the filesystem lacks atomic exchange.

The legacy HTML backend and the web target use the same DOM functions for
App, VStack, HStack, Spacer, Divider and Text. The web target builds its other
widgets in Rust from [DOM primitives](#dom-primitives). For a horizontal counter,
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

The web target also builds these, following the [shared semantics](../ui/semantics.md):

- `SecureField` and `TextArea`, which report their whole text like `TextField`
  and accept `stateBindTextfield`.
- `Picker`, `WheelPicker` and `RadioGroup`, each a drop-down list as on macOS,
  with their add, get-selected and set-selected calls. The callback receives the
  selected index.
- `DatePicker`, a date input that reports `yyyy-MM-dd`, with
  `datePickerSetDate` and `datePickerGetSelectedDate`. As on the native
  backends it cannot be cleared.
- `textareaSetString`, `textareaGetString`, `Label`, `Image(url, alt)`,
  `Disclosure` (a titled section) and `BloomView` (a sized canvas).
  `textfieldSetInputType` does nothing, as on the native backends.
- `ProgressView`, indeterminate until `progressviewSetValue`, and
  `toggleSetState`.
- `stateBindSlider` and `stateBindToggle`, which move the widget on each later
  write to the state.
- `Section`, `ZStack`, and `ScrollView` with `scrollviewSetChild`, which
  replaces the previous content.
- `ImageSymbol`, which draws `symbols/<name>.svg` from beside the page in the
  current text colour. The app ships those files.
- `widgetSetWidth`, `widgetSetHeight` (negative and non-finite values are
  ignored), `widgetSetBackgroundGradient`, `buttonSetBordered` and
  `textSetDecoration`.

It also builds the layout, widget-tree, style, animation and navigation calls:

- `VStackWithInsets`, `HStackWithInsets`, `LazyVStack` with `lazyvstackUpdate`,
  `lazyvstackSetRowHeight` and `lazyvstackSetScrollEndCallback` (see
  [LazyVStack](../ui/layout.md#lazyvstack)), `SplitView`, `frameSplitCreate`, `ImageFile`,
  `imageSetSize` and `imageSetTint`.
- `widgetAddChildAt`, `widgetRemoveChild`, `widgetReorderChild`,
  `widgetClearChildren`, `widgetAddOverlay`, `widgetSetOverlayFrame`,
  `widgetMatchParentWidth`/`Height`, `widgetSetHugging`, `stackSetAlignment`,
  `stackSetDistribution`, the `scrollview` offset and scroll calls, and
  `ForEach` over a `State`.
- The other `textSet*`, `textfieldSet*` and `buttonSet*` setters,
  `widgetSetControlSize`, `widgetSetAccessibilityLabel` and the other
  `widgetSetAccessibility*` setters (ARIA attributes), `accessibilityAnnounce`,
  `Text(content, id)` with `setText`, and `showToast`.
- `widgetAnimateOpacity`, `widgetAnimatePosition`, `NavStack`, `navstackPush`
  and `navstackPop`.

As on `--target web-legacy`, the appearance colour setters, `buttonSetImage`,
`buttonSetImagePosition` and `stackSetDetachesHidden` do nothing. Unlike it,
`ForEach` over a `State` renders its rows, and `SplitView`, `NavStack`,
`ImageFile` and `widgetAddChildAt` work.

`--target web-legacy` differs in three of them: its `ZStack` places the children side
by side, its gradient runs left to right only for a direction of exactly `1`,
and its fixed height can shrink. `--target web` follows the shared semantics, and draws a `gradient` style's `angle` as the CSS angle.

It also implements [events](../ui/state.md#events) and the clipboard:

- `widgetSetOnClick`, `widgetSetOnHover` (the callback gets `true` on enter and
  `false` on leave) and `widgetSetOnDoubleClick`.
- `textfieldFocus`, `textfieldBlurAll`, `textfieldSetOnSubmit` and
  `textfieldSetOnFocus`.
- `addKeyboardShortcut`, which takes exactly the modifiers given. Modifier `1`
  is Cmd on Apple platforms and Ctrl elsewhere. `registerGlobalHotkey` does
  nothing: a page cannot hear keys while another application has the keyboard.
- `onKeyDown`, `onKeyUp`, `onAppKeyDown`, `onAppKeyUp`, `focus`, `blur`,
  `isKeyDown` and `currentModifiers`. Focus is logical and only routes keys.
- `clipboardWrite` and `clipboardRead`. The read waits for the browser. A read
  refused for lack of a user gesture or permission (WebKit refuses reads from
  event callbacks) returns `undefined`, as a native read without text does.

It also implements menus, windows, [dialogs](../ui/dialogs.md), the app lifecycle
and the router, with the shared semantics where `--target web-legacy` differs:

- `menuCreate`, `menuAddItem`, `menuAddItemWithShortcut`, `menuAddSeparator`,
  `menuAddSubmenu`, `menuClear`, `menuBarCreate`, `menuBarAddMenu`,
  `menuBarAttach` and `widgetSetContextMenu`. A menu opens from the bar or on
  right-click, and a shortcut fires its item. `menuAddStandardAction` adds a
  disabled item: a page cannot send a platform selector.
- `toolbarCreate`, `toolbarAddItem` and `toolbarAttach`, which puts the toolbar
  in the given window, or above the app when the handle is not a window.
- `Window` and its methods. A window is a floating panel, hidden until `show()`.
- `alert` and `alertWithButtons` open an in-page dialog with the given buttons.
  `sheetCreate`, `sheetPresent` and `sheetDismiss` show the body modally.
- `openFileDialog` and `openFolderDialog` pass the picked file's or folder's
  name, `openFileDialogData` a file's name and contents. `saveFileDialog` asks for a name
  with the browser's prompt. Each passes an empty string on cancel.
- `onActivate` runs at startup and when the page becomes visible again, `onTerminate` as it
  goes away, and `appSetTimer` repeats.
- `Link`, `routerNavigate`, `routerOnChange` and `routerCurrentPath` over the
  browser's history.
- `textfieldGetString` and `textfieldSetString`.

The window options of `App`, `appSetMinSize` and `appSetMaxSize` do nothing:
the browser owns the frame. So do the `tray*` calls.

The shared source is
`crates/perry/src/commands/compile/run_pipeline/ui_dom.js`. Each `// @dom` section occupies the
matching slot in `wasm_runtime.js` before minification. Keep the two sets of
markers in the same order. The legacy `__perryUiDispatch` table and
`callWasmClosure` still handle legacy values.

For the web target, load `UI_DOM_JS` and `web-dom.js` in the same browser scope.
`createWebDomImports({ getMemory, resolveCallback, onRun })` returns the DOM
functions for the Wasm `env` namespace, not a complete import object.

- `getMemory()` supplies the current instance's WebAssembly memory. Text,
  titles and font families are copied from guest strings during each call.
  No view is cached across memory growth.
- `resolveCallback(id, kind)` returns a host function for an opaque i32 ID;
  `kind` names the widget in errors. The guest retains the closure before
  listening on a node with that ID. The host owns invocation; the element stores
  only the function, never a boxed guest value. Detaching an element keeps both
  ([widget release](../ui/semantics.md)).
- `onRun(app)` receives the i64 app handle when the guest runs the app.
  The loader owns event-loop handoff.

Widget handles cross the boundary as i64 (JavaScript BigInt). The adapter
follows `perry-dispatch` for `Text`, `textSetString` and `widgetAddChild`.
Native lowering sends the stack spacing, individual children and app body
separately. Rust owns State and sends updated text through
`perry_ui_text_set_string`; the DOM does not evaluate bindings.

## DOM primitives

The web target writes its Rust widgets to the DOM through these imports. The calls
listed below the table, and `perry_dom_get_property`, `perry_dom_load_image` and
`perry_dom_camera_sample`, return a value:

| Import | Effect |
|---|---|
| `perry_dom_create(node, tag)` | Creates a detached element. |
| `perry_dom_set_text(node, text)` | Replaces the element's text content. |
| `perry_dom_set_attribute(node, name, value)` | Sets an HTML attribute. |
| `perry_dom_set_style(node, name, value)` | Sets an inline CSS property; an empty value removes it. |
| `perry_dom_listen(node, kind, listener)` | Calls callback ID `listener` on an event. Kind 0 is a click, 1 a text input (passes the value), 2 a selection change (passes the index); ID 0 fails. |
| `perry_dom_set_property(node, name, value)`, `perry_dom_get_property(node, name)` | Writes or reads a numeric element property. |
| `perry_dom_insert(parent, child, index)`, `perry_dom_remove(parent, child)`, `perry_dom_move(parent, from, to)`, `perry_dom_clear(parent)` | Edits the children; a section or disclosure title is not counted. |
| `perry_dom_restack(node)` | Sizes the children again for the stack's distribution. |
| `perry_dom_push_page(node, page)`, `perry_dom_pop_page(node)` | Swaps the children for a page and back. |
| `perry_dom_animate(node, name, from, to, seconds)` | Transitions a style from its current value, or `from` when unset. |
| `perry_dom_scroll_into_view(node)`, `perry_dom_toast(text)` | Scrolls to an element; queues a toast. |
| `perry_dom_on(node, event, listener)` | Adds a pointer, submit or focus listener. |
| `perry_dom_on_shortcut(key, modifiers, listener, node)` | Listens for one key combination on the document; silent once `node`, a menu item, is cleared. |
| `perry_dom_on_keys(listener)` | Passes every key event of the document as text. |
| `perry_dom_focus(node, focus)` | Focuses or blurs; node 0 blurs the focused element. |
| `perry_dom_clipboard_write(text)` | Writes the clipboard. |
| `perry_dom_canvas(node, name, text, args)` | Calls a 2D context method, or assigns the property. The backing store follows the screen's density. |
| `perry_dom_canvas_gradient(node, args, colors)`, `perry_dom_canvas_image(node, image, args)` | Fills a polygon with a linear gradient; draws an image. |
| `perry_dom_load_image(node, url)` | Suspends until the image decodes; 0 when it cannot. |
| `perry_dom_on_pick(node, listener)` | Passes clicks in `data-perry-pick` elements and up and down arrow keys as text. |
| `perry_dom_on_visible(node, listener)` | Reports which part of a node can be seen, in pixels below its top, as text. |
| `perry_dom_camera(node, action)`, `perry_dom_camera_sample(node, x, y)` | Stops, starts, pauses or resumes a `getUserMedia` stream; reads one pixel of it. |
| `perry_dom_on_tap(node, listener)` | Passes the normalized position of each click as text. |
| `perry_dom_camera_frames(node, listener)`, `perry_dom_camera_frame(node, rgb, width, height)` | Reports each new video frame, one at a time (listener 0 stops); copies it as RGB. |
| `perry_dom_webview_create(node, listener)`, `perry_dom_webview(node, op, text)` | Binds a sandboxed iframe to its callbacks; loads, guards, scripts and clears it. |
| `perry_dom_mount(node, top)` | Attaches a node above the app's root, or at the end of the page. |
| `perry_dom_modal(node, state)` | Closes (0), opens (1) or removes (2) a `<dialog>`. |
| `perry_dom_popup(anchor, popover, mode)` | Opens a popover from a click or a context menu. |
| `perry_dom_pick_file(accept, data, listener)` | Opens the file picker. |
| `perry_dom_push_url(url)` | Adds a history entry. |
| `perry_dom_every(milliseconds, listener)` | Calls the listener repeatedly. |
| `perry_dom_on_route(listener)`, `perry_dom_link(node, href, listener)` | Reports back, forward and link navigation. |

`perry_dom_clipboard_read()` suspends the guest, lends the text through
`perry_web_input_reserve` and returns its length, or -1.
`perry_dom_value(node)`, `perry_dom_prompt(message, initial)` and
`perry_dom_location()` lend their text the same way.

`node`, `kind`, `event`, `listener`, `state`, `mode` and flags are i32. `tag`, `key`, `text`, `name`, `value`, `url`, `href` and `accept` are each
a `(ptr, len)` pair naming UTF-8 bytes in guest memory, copied during the call.
Rust also builds stacks and appends nodes with the `perry_ui_vstack_create`,
`perry_ui_hstack_create` and `perry_ui_widget_add_child` imports. Rust allocates
even node IDs from 2^16, inside the small-handle band (the host takes the odd
ones), and the host stores the element in the `ui_dom.js` handle
table, so the shared style and child functions accept these widgets too.

Widget behavior is in `crates/perry-runtime/src/web_ui/mod.rs`, written against
the small `Host` interface. Tag names, node IDs and the imports are in
`web_ui/dom.rs`, the web implementation of that interface.

The browser suite in `tests/web-runtime/` covers this seam
([how to run it](../testing/web-runtime.md#browser-suite)). `dom-seam.test.mjs`
drives the imports with a hand-written guest and checks the label after memory
growth; it tests no guest State, GC or compiler. `counter.test.mjs`,
`layout.test.mjs` and `styles.test.mjs` compile real programs and documentation
examples and check guest callbacks, child order, spacer growth and computed
styles in both browsers.

## State and listener lifetime

The web runtime keeps state values and closures in the guest. The DOM adapter
holds integer listener IDs, not Perry values, closure addresses or JavaScript
copies of NaN-boxed payloads. Scope IDs to the WebAssembly instance that
issued them. They are positive, never recycled within that instance, and
creation returns zero on exhaustion.

### Guest calls

The compiler uses the UI dispatch table's existing State operations:

| Symbol | Wasm parameters | Result |
| --- | --- | --- |
| `perry_ui_state_create` | initial: f64 | i64 |
| `perry_ui_state_get` | state: i64 | f64 |
| `perry_ui_state_set` | state: i64, value: f64 | void |
| `perry_ui_state_on_change` | state: i64, closure: f64 | void |
| `perry_ui_state_bind_text_numeric` | state: i64, text: i64, prefix: i64, suffix: i64 | void |
| `perry_ui_state_bind_visibility` | state: i64, show: i64, hide: i64 | void |
| `perry_ui_state_bind_textfield` | state: i64, field: i64 | void |

A stale read returns Perry `undefined`. Stale writes and registrations are
ignored. Bind copies the two guest StringHeader affixes (zero means empty)
and renders immediately. Each write updates bound labels before calling
listeners with the assigned value in registration order. Numeric labels
support numbers and strings, not arbitrary object coercion. The adapter's
`env.perry_ui_text_set_string(text: i64, text_ptr: i64)` must copy the guest
string synchronously, before reentering the guest or returning.

`stateBindVisibility(state, show, hide)` takes two widget handles, not a
widget and a boolean. The guest shows the first widget when the value is
truthy and the second when it is falsy. Pass zero for no second widget.
It renders immediately, then after numeric labels and before change
listeners on each write. The DOM sink `env.perry_ui_set_widget_hidden`
takes a widget handle and an i64 hidden flag (0 or 1). It leaves the
widget mounted and restores its inline display value and priority when
shown. Visibility does not require the page to allow inline stylesheets.

The guest button wrapper calls `perry_web_callback_retain(closure: f64) -> i32`
once per registration. Zero means rejection. Multiple registrations of the
same closure share a mutable GC slot but own distinct IDs.

### Host dispatch and disposal

- `perry_web_callback_invoke(id: i32) -> i32` calls a live button closure
  with no arguments. Detaching its element keeps the registration
  ([widget release](../ui/semantics.md)).
- `perry_web_state_release(state: i64) -> i32` drops the value, label and visibility bindings
  and change subscriptions. It does not release retained buttons.
- The calls above return one on success, zero for an unknown or released ID.
  At teardown detach DOM listeners and call `perry_web_dispose() -> void`
  to release all remaining registrations. Disposal does not rewind IDs.

A notification snapshots registration counts, not heap addresses. New
registrations wait until the next write. Nested writes run synchronously;
the outer notification keeps its own argument rooted. Releasing the state
during a callback cancels its remaining notifications. Moving collection
rewrites the registry slots and temporary runtime handles independently.

### Toggle and Slider

The guest constructors use the same callback registry as Button. The DOM
copies the Toggle label synchronously and sends checkbox changes as 0 or 1.
Slider starts at the lower bound and sends numeric input events. Creating
a control does not set a State cell: the slider example starts at 0 while
its label shows the initial State value of 50.

The session queues the ID and primitive event value together and awaits
`perry_web_control_invoke(id: i32, input: f64) -> i32` on the same queue as
button clicks. Rust looks up the control kind, boxes Toggle values as Perry
booleans and passes finite, in-range Slider values as numbers. Invalid
values, button IDs and released IDs return zero without calling the closure.
As for buttons, detaching keeps these registrations; only disposal revokes them.

`tests/web-runtime/controls.test.mjs` checks both documented examples in
Chromium and WebKit ([how to run it](../testing/web-runtime.md#browser-suite)).

### TextField

A text edit crosses the boundary as UTF-8 bytes in guest memory, never as a
pointer or a JavaScript copy of a Perry value. On the event queue, the adapter
calls `perry_web_input_reserve(len: i32) -> i32` (zero means failure), writes
the bytes, and calls `perry_web_text_invoke(id: i32) -> i32` with no guest call
in between. The guest builds its own string, writes it to every state bound to
that field, then calls the `onChange` closure, so a closure that stores a
transformed value wins.

`stateBindTextfield` renders the state into the field immediately and on each
write through `env.perry_web_textfield_set_string(field: i64, text_ptr: i64)`.
The adapter skips that write while a newer edit of the field is still queued,
which keeps typing from being overwritten by an older value. `SecureField` and
`TextArea` are not supported on this target.
