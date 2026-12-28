# State and events

A state is a value that the window follows: when you set it, the widgets that use it change. Events are the
other direction: the user clicks or types, and your function runs. Every app with more than fixed text needs
both.

## Creating State

```typescript
{{#include ../../examples/ui/state/snippets.ts:creating}}
```

`State(initialValue)` creates a reactive state container.

## Reading and Writing

```typescript
{{#include ../../examples/ui/state/snippets.ts:read-write}}
```

Every `.set()` call re-renders the widget tree with the new value.

## Reactive Text

Template literals with `state.value` update automatically:

```typescript
{{#include ../../examples/ui/state/snippets.ts:reactive-text}}
```

This works because Perry detects `state.value` reads inside template literals
and creates reactive bindings.

## Binding Inputs to State

Input widgets expose an `onChange` callback. Forward that into a state's
`.set(...)` to keep the state in sync as the user types/toggles/drags:

```typescript
{{#include ../../examples/ui/state/snippets.ts:bind-textfield}}
```

Input control signatures:
- `TextField(placeholder, onChange)` — text input, `onChange: (value: string) => void`
- `SecureField(placeholder, onChange)` — password input, `onChange: (value: string) => void`
- `Toggle(label, onChange)` — boolean toggle, `onChange: (value: boolean) => void`
- `Slider(min, max, onChange)` — numeric slider, `onChange: (value: number) => void`
- `Picker(onChange)` — dropdown, `onChange: (index: number) => void`; items via `pickerAddItem`
- `WheelPicker(onChange)` — spinning selector on touch platforms and a scrollable selector elsewhere; items via `wheelPickerAddItem`
- `RadioGroup(onChange)` — radio buttons on the web, a picker on native targets, `onChange: (index: number) => void` (not called on tvOS); items via `radioGroupAddItem`

For programmatic-to-UI sync (state-drives-widget) use the dedicated binders:
`stateBindTextfield`, `stateBindSlider`, `stateBindToggle`, `stateBindTextNumeric`,
`stateBindVisibility`.

## onChange Callbacks

Listen for state changes with the free-function `stateOnChange`:

```typescript
{{#include ../../examples/ui/state/snippets.ts:on-change}}
```

## ForEach

Render a list from numeric state (the index count):

```typescript
{{#include ../../examples/ui/state/snippets.ts:foreach}}
```

> **Note:** `ForEach` iterates by index over a numeric state. Keep a count
> state in sync with your array, then read the items via `array.value[i]`
> inside the closure.

`ForEach` re-renders the list when the count state changes:

```typescript
{{#include ../../examples/ui/state/snippets.ts:foreach-mutate}}
```

### Keyed ForEach

When the rows come from an array, pass the array state and a key function.
Rows are matched by key, so a change to the array touches only the rows that
changed:

```typescript
{{#include ../../examples/ui/state/snippets.ts:foreach-keyed}}
```

- `key(item, index)` returns a string or a number that is unique in the list.
  Numbers compare by value (`-0` equals `0`, `NaN` equals `NaN`) and strings by
  content. A key that appears twice makes its later occurrence a new row, so
  keep keys unique. Any other key type compares by identity.
- `render(item, index)` runs once per new key. `item` and `index` are
  `State` values: when a key stays but its item (`!==`, with `NaN` equal to
  `NaN`) or position changes,
  the row's states are set and the bindings inside the row update; `render`
  does not run again.
  Annotate both parameters as `State<...>`: an unannotated parameter is read
  as a plain value, so `.value` on it is `undefined`.
- A kept row keeps its native view, so focus, scroll position and input text
  survive inserts, removals and reorders around it. Rows that leave the list
  are removed and their bindings disposed; only the rows that must change
  position move.
- A value that is not an array renders no rows.
- A throw from `key` or `render` reaches the `set` that started the update. A
  throwing `key` leaves the rows as they were; a throwing `render` removes the
  rows, and the next change renders the list afresh.
- Use the count form for a plain repeat of `n` rows.

### Binding lifetime

Bindings created inside a `ForEach` row (text and input bindings, `onChange`
callbacks, nested `ForEach`es) live as long as that row. A re-render removes
the discarded rows' bindings, so later `set` calls only reach the live rows
and the discarded rows' callbacks no longer pin what they captured. Bindings
created outside any `ForEach` row last for the life of the app.

On macOS, iOS, tvOS, visionOS and Android the widgets a row creates share
that lifetime too, and so do the widgets a `LazyVStack` row creates,
which live until the row scrolls out or the list reloads. Once a
widget is released its handle reaches nothing: calls that pass it do nothing, and later
widgets get new handles. Do not keep a row's widget past its row. The other
platforms keep every widget for the life of the app.

## Conditional Rendering

Use state to conditionally show widgets:

```typescript
{{#include ../../examples/ui/state/snippets.ts:conditional}}
```

## Multi-State Text

Text can depend on multiple state values:

```typescript
{{#include ../../examples/ui/state/snippets.ts:multi-state}}
```

## State with Objects and Arrays

```typescript
{{#include ../../examples/ui/state/snippets.ts:object-state}}
```

> **Note**: State uses identity comparison. You must create a new array/object
> reference for changes to be detected. Mutating in-place without calling
> `.set()` with a new reference won't trigger updates.

## Complete Example

```typescript
{{#include ../../examples/ui/state/todo_app.ts}}
```

<<<<<<< HEAD
This program is built and run by CI (`scripts/test/run_doc_tests.sh`), so the
snippet above always matches the compiled artifact under
[`docs/examples/ui/state/todo_app.ts`](../../examples/ui/state/todo_app.ts).

=======
>>>>>>> origin/main
## Under `perry dev`

`perry dev` keeps number and boolean state values across its rebuild restart;
see [`perry dev`](../cli/commands.md#dev) for the matching rules and limits.

## Events {#events}

`onChange` functions belong to the input widgets above. For everything else there are functions that take the
widget first.

### Click, double click and hover

```typescript
{{#include ../../examples/ui/events/snippets.ts:on-click}}
```

```typescript
{{#include ../../examples/ui/events/snippets.ts:on-double-click}}
```

```typescript
{{#include ../../examples/ui/events/snippets.ts:on-hover}}
```

The hover function runs once when the pointer enters. There is none for leaving, and none on iOS and Android.

### Keyboard shortcuts {#shortcuts}

They work while the app is in front:

```typescript
{{#include ../../examples/ui/events/snippets.ts:keyboard}}
```

The number is the sum of the extra keys: `1` is Cmd (Ctrl on Windows and Linux), `2` Shift, `4` Option or Alt, `8`
Control on macOS. So `3` is Cmd+Shift. [Menu items](menus.md) can have shortcuts as well.

A global hotkey also works while another app is in front:

```typescript
{{#include ../../examples/ui/events/snippets.ts:global-hotkey}}
```

**Global hotkeys work on macOS and Windows only.** Elsewhere the call does nothing.

### An app with events

```typescript
{{#include ../../examples/ui/events/complete.ts}}
```
