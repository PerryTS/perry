# UI on `--target web`

How [`perry/ui`](../ui/overview.md) becomes HTML elements when a program is compiled for the
[browser](../platforms/web.md). Read this before you add a widget there, or change what crosses
between WebAssembly and the page.

The widgets, their state and all callbacks live in the program. The page only holds elements and
numbers. A widget that the web does not have makes the link fail with
`undefined symbol: perry_ui_<name>`; [More widgets](../ui/more-widgets.md) lists them.

To try a change, compile an example and serve it:

```sh
perry compile docs/examples/ui/counter.ts --target web -o counter/
python3 -m http.server 8000 --bind 127.0.0.1 --directory counter
```

## Where the code is

| Part | File |
|---|---|
| Behavior of the widgets, in Rust | `crates/perry-runtime/src/web_ui/`, written against its `Host` interface |
| Tag names, node numbers and the imports | `web_ui/dom.rs`, the implementation of `Host` for the page |
| The functions that touch the DOM | `crates/perry/src/commands/compile/run_pipeline/ui_dom.js` |

`App`, the stacks, `Spacer`, `Divider` and `Text` are written in `ui_dom.js` and shared with the
older `--target web-legacy`. Each `// @dom` section fills the slot of the same name in
`wasm_runtime.js`, so keep the markers of both files in the same order. All other widgets are built
in Rust from the primitives below.

The two targets differ on purpose. `--target web` follows [the rules that all platforms
share](../ui/semantics.md); the older one puts the children of a `ZStack` side by side, reads a
gradient's direction only when it is exactly `1`, and lets a fixed height shrink.

Some calls do nothing in a page: the window options of `App`, `appSetMinSize`, `appSetMaxSize`, the
`tray*` calls, `registerGlobalHotkey`, and the setters for a button's image. `menuAddStandardAction`
adds a disabled item.

## Connecting the page

`createWebDomImports({ getMemory, resolveCallback, onRun })` returns the DOM functions for the
module's `env` imports.

- `getMemory()` gives the memory of the instance. Text is copied out during each call, and no view
  of the memory is kept, because it can grow.
- `resolveCallback(id, kind)` turns the number of a callback into a function. The element keeps only
  that function, never a value of the program.
- `onRun(app)` runs when the program starts its app, and hands over to the event loop.

A widget handle is an i64 (a `BigInt` in JavaScript). Rust gives its nodes even numbers from 2^16,
and the page the odd ones, so the shared functions accept both.

## DOM primitives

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

`perry_dom_clipboard_read()` suspends the program and returns the length of the text, or -1.
`perry_dom_value(node)`, `perry_dom_prompt(message, initial)` and `perry_dom_location()` return text
the same way: the page writes it to memory that `perry_web_input_reserve` gave it.
`perry_dom_get_property`, `perry_dom_load_image` and `perry_dom_camera_sample` return a number.

`node`, `kind`, `event`, `listener`, `state`, `mode` and flags are i32. Text arguments are a pair of
pointer and length that names UTF-8 bytes.

## State and listener lifetime

The program keeps the value of a `State` and the closures. The page has only numbers of listeners.
They are positive, belong to one instance, and are never used twice; zero means that none was left.

| Symbol | Wasm parameters | Result |
| --- | --- | --- |
| `perry_ui_state_create` | initial: f64 | i64 |
| `perry_ui_state_get` | state: i64 | f64 |
| `perry_ui_state_set` | state: i64, value: f64 | void |
| `perry_ui_state_on_change` | state: i64, closure: f64 | void |
| `perry_ui_state_bind_text_numeric` | state: i64, text: i64, prefix: i64, suffix: i64 | void |
| `perry_ui_state_bind_visibility` | state: i64, show: i64, hide: i64 | void |
| `perry_ui_state_bind_textfield` | state: i64, field: i64 | void |

- A read of a released state gives `undefined`, and a write to one does nothing.
- A write updates the bound labels first, then visibility, and then calls the listeners in the order
  in which they were added. A label accepts numbers and strings.
- A listener added during a write waits for the next one. A write inside a listener runs at once.
- `stateBindVisibility(state, show, hide)` takes two widgets, not a widget and a boolean. Zero means
  no second widget. A hidden widget stays in the page.
- A collection rewrites the registered closures.

### Callbacks

`perry_web_callback_retain(closure)` registers a closure and returns its number. The same closure
registered twice has two numbers. The page puts every event into one queue and calls:

| Event | Call |
|---|---|
| A click | `perry_web_callback_invoke(id)` |
| A toggle or a slider | `perry_web_control_invoke(id, input)`. Rust makes a boolean or a number of it, and refuses a value outside the range |
| Text | `perry_web_input_reserve(len)`, then the bytes, then `perry_web_text_invoke(id)`, with nothing in between |

They return one for a live number and zero otherwise.

- Taking an element out of the page [does not release its callback](../ui/semantics.md).
- `perry_web_state_release(state)` drops the value, its bindings and its listeners.
- When the page ends, remove the DOM listeners and call `perry_web_dispose()`, which releases the
  rest.

**Text fields.** An edit goes first to every state bound to the field and then to `onChange`, so an
`onChange` that stores a changed text wins. A write to the state changes the field through
`perry_web_textfield_set_string`. The page skips that write while a newer edit waits in the queue,
so typing is not overwritten by an older value.

## Tests

`tests/web-runtime/` runs in Chromium and WebKit ([how](../testing/web-runtime.md#browser-suite)).
`dom-seam.test.mjs` drives the imports with a guest written by hand; the other files compile real
programs and the examples of this documentation.
