# WASIP1 web state and listener lifetime

The web runtime keeps state values and closures in the guest. The DOM adapter
holds integer listener IDs, not Perry values, closure addresses or JavaScript
copies of NaN-boxed payloads. Scope IDs to the WebAssembly instance that
issued them. They are positive, never recycled within that instance, and
creation returns zero on exhaustion.

## Guest calls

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

## Host dispatch and disposal

- `perry_web_callback_invoke(id: i32) -> i32` calls a live button closure
  with no arguments. Remove the DOM listener and call
  `perry_web_callback_release(id: i32) -> i32` when detaching it.
- `perry_web_state_release(state: i64) -> i32` drops the value, label and visibility bindings
  and change subscriptions. It does not release independently retained buttons.
- The calls above return one on success, zero for an unknown or released ID.
  At teardown detach DOM listeners and call `perry_web_dispose() -> void`
  to release all remaining registrations. Disposal does not rewind IDs.

A notification snapshots registration counts, not heap addresses. New
registrations wait until the next write. Nested writes run synchronously;
the outer notification keeps its own argument rooted. Releasing the state
during a callback cancels its remaining notifications. Moving collection
rewrites the registry slots and temporary runtime handles independently.

## Toggle and Slider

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
Detach and disposal revoke these registrations just like button callbacks.

With a web-runtime compiler, WASIP1 archive and local Playwright browsers,
run `node scripts/web_runtime_controls.cjs` to check both documented examples.

## TextField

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
