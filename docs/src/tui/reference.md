# Terminal UI reference

The widgets and hooks of `perry/tui`. Start with [Terminal UI](overview.md).

## Widgets

| Widget | What it draws |
|---|---|
| `Box(style?, children?)` | Its children, below or beside each other. |
| `Text(text, style?)` | A text. |
| `Spacer()` | Empty space that pushes its neighbours apart. |
| `Input(value, cursor?)` | One line of text with a cursor. |
| `TextArea(value)` | Text with several lines. |
| `List(items, selected?)` | One line for each text; the selected one stands out. |
| `Select(items, selected)` | The same with a mark in front of the selected one. |
| `ProgressBar(value, max, width)` | A bar. |
| `Spinner(frame)` | One of the signs `-`, `\`, `\|`, `/`. You count `frame` up. |
| `AnimatedSpinner({ interval?, frames? })` | A sign that turns by itself. |
| `Table({ headers, rows, selected? })` | A table. `rows` is a list of lists of texts. |
| `Tabs({ tabs, active, body })` | A row of tabs, and from the list `body` the one that is active. |

The widgets only draw. `Input`, `TextArea`, `List`, `Select` and `Tabs` do **not** react to keys by themselves:
keep the value in a state and change it in `useInput`.

```typescript,no-test
const [index, setIndex] = useState(0);
useInput((key: string) => {
  if (key === "\x1b[A") setIndex(Math.max(0, index - 1));                  // up
  if (key === "\x1b[B") setIndex(Math.min(items.length - 1, index + 1));   // down
});
return Select(items, index);
```

### Style of `Box`

| Field | Values |
|---|---|
| `flexDirection` | `"column"` (default) or `"row"` |
| `justifyContent` | `"start"`, `"center"`, `"end"`, `"space-between"`, `"space-around"` |
| `alignItems` | `"start"`, `"center"`, `"end"`, `"stretch"` |
| `gap` | Cells between the children |
| `padding` | A number, or `{ top, right, bottom, left }` |
| `width`, `height`, `flexBasis` | Cells, or a text such as `"50%"` |
| `flexGrow`, `flexShrink` | `1` to fill the free space, or to get smaller when there is too little |

### Style of `Text`

`color` and `backgroundColor` take `"#rrggbb"` or a name: `black`, `red`, `green`, `yellow`, `blue`, `magenta`,
`cyan`, `white`, or one of these with `bright` in front. `bold`, `dimColor`, `italic`, `underline`, `inverse` and
`strikethrough` are `true` or `false`.

Wide characters such as Chinese ones and emoji count as two cells. One that does not fit at the edge is left
out.

## Hooks

Call the hooks in the same order each time, so not inside an `if` or a loop.

| Hook | What it does |
|---|---|
| `useState(initial)` | Gives `[value, set]`. `set` draws again, unless the value is the same. It takes a value, not a function. |
| `useRef(initial)` | A box with `.get()` and `.set(v)`, not `.current`. It does not draw again. |
| `useMemo(fn, deps)` | Computes again only when `deps` change. |
| `useEffect(fn, deps?)` | Runs `fn` after a change of `deps`; `[]` means once. **A clean-up function that `fn` returns is not called.** |
| `useInput(handler)` | Calls `handler` with each key. |
| `useInputBytes(handler)` | Gives the raw bytes as a `Uint8Array`. |
| `useFocus(autoFocus, isActive)` | Takes `1` or `0` twice, and says whether this field has the focus. |
| `useFocusManager()` | `focusNext()`, `focusPrevious()` and `focus(id)`; the first field is 1. |
| `useApp()` | `exit()` and `waitUntilExit()`. |
| `useStdout()` | `columns()` and `rows()`, both functions, and `write(text)`. Without a terminal the size is 80 by 24. |

### Keys

| Key | Text |
|---|---|
| Enter | `"\r"` or `"\n"` |
| Backspace | `"\x7f"` or `"\b"` |
| Up, down, right, left | `"\x1b[A"`, `"\x1b[B"`, `"\x1b[C"`, `"\x1b[D"` |
| Tab, Shift-Tab | `"\t"`, `"\x1b[Z"`; they also move the focus |
| Ctrl-C | `"\x03"` |

Only the last `useInput` or `useInputBytes` counts. Use one handler and let it ask which field has the focus.

`useInputBytes` is for programs that need every byte, for example to read pasted text exactly. A character can
be split between two calls, and Tab does not move the focus.
