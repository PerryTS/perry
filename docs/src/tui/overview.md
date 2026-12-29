# Terminal UI

`perry/tui` draws an interactive screen in the terminal: menus, forms, progress, dashboards. If you know
[Ink](https://github.com/vadimdemedes/ink), it works the same way. For output that only scrolls by,
`console.log` is enough.

```typescript,no-test
import { Box, Text, useState, useInput, run, exit } from "perry/tui";

run(() => {
  const [n, setN] = useState(0);

  useInput((key: string) => {
    if (key === "+") setN(n + 1);
    if (key === "-") setN(n - 1);
    if (key === "q") exit();
  });

  return Box([Text("count: " + n)]);
});
```

```bash
perry compile app.ts -o app && ./app
```

`run` takes over the terminal and calls your function each time something changes. When the program ends, the
terminal looks as it did before. The code after `run` then continues.

**Give the program a way out**: Ctrl-C arrives as the key `"\x03"`, and nothing happens unless you call
`exit()`.

All widgets and hooks are in the [Terminal UI reference](reference.md).

## JSX

Use the widgets as functions: `Box({ gap: 1 }, [Text("hi")])`. `<Box>` and `<Text>` do not work. Your own
components may be written as `<App />`.

## A form with two fields

Tab and Shift-Tab move from field to field:

```typescript,no-test
import { Box, Text, useState, useFocus, useInput, run, exit } from "perry/tui";

run(() => {
  const nameFocused = useFocus(1, 1);    // has the focus first
  const emailFocused = useFocus(0, 1);
  const [name, setName] = useState("");
  const [email, setEmail] = useState("");

  useInput((key: string) => {
    if (key === "\x03") exit();
    if (key.length === 1 && key >= " " && key <= "~") {
      if (nameFocused) setName(name + key);
      else if (emailFocused) setEmail(email + key);
    }
  });

  return Box({ flexDirection: "column", padding: 1, gap: 1 }, [
    Text((nameFocused ? "> " : "  ") + "Name:  " + name),
    Text((emailFocused ? "> " : "  ") + "Email: " + email),
    Text("Tab: next field · Ctrl+C: quit", { dimColor: true }),
  ]);
});
```

## Fast typing and pasted text {#stale-values}

Several keys can arrive before the screen is drawn again. The handler then sees the same old `n` each time, so
`setN(n + 1)` for `+++` counts to 1 and not to 3. Keep such a value in `useRef`, and use a state only to draw
again:

```typescript,no-test
const text = useRef("");
const [, redraw] = useState(0);

useInput((key: string) => {
  if (key.length === 1 && key >= " " && key <= "~") {
    text.set(text.get() + key);
    redraw(text.get().length);
  }
});
```

## Test it without a terminal {#headless}

With these variables the program uses no terminal. It takes the keys from the variable and prints the last
screen as plain text:

```bash
PERRY_TUI_HEADLESS=20x3 PERRY_TUI_INPUT='++\e[Aq' ./app
```

`PERRY_TUI_HEADLESS` is the size, columns by rows. In `PERRY_TUI_INPUT` you can write `\n`, `\r`, `\t`, `\e`
for Escape, `\\` and `\xHH`. Each key is handled before the next one comes. The program ends when it calls
`exit()` or when the keys are used up; it does not wait for timers or the network.
