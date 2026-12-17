# Terminal UI Overview

`perry/tui` is a native terminal-UI engine built into the Perry runtime. It targets the same use cases as [ink](https://github.com/vadimdemedes/ink) (interactive CLIs, dashboards, REPLs, log viewers) but compiles to native code — no Node, no React reconciler, no fiber tree. Your code runs as a single static binary that does a double-buffered ANSI diff each frame.

## When to use `perry/tui`

| You want… | Use |
|---|---|
| An interactive CLI tool (prompts, menus, live progress) | **`perry/tui`** |
| A long-running terminal dashboard / log viewer | **`perry/tui`** |
| A native desktop / mobile app | [`perry/ui`](../ui/overview.md) |
| A one-shot script that just prints to stdout | Plain `console.log` |

`perry/tui` enters the terminal's [alternate screen buffer](https://invisible-island.net/xterm/ctlseqs/ctlseqs.html#h2-The-Alternate-Screen-Buffer) (so your scrollback isn't polluted), captures raw-mode keypresses, and re-renders only the cells that changed between frames. Its double-buffered grid stores complete graphemes at their terminal-column positions, reserving continuation cells for wide text.

Cursor positions retain the full `u16` grid dimensions, including rows or columns beyond 255 and 999. Grid indices are zero-based; the renderer converts them to one-based ANSI coordinates without truncation.

## Quick Start

The smallest interactive `perry/tui` program — a counter that increments on `+`, decrements on `-`, and quits on `q`:

```typescript,no-test
import { Box, Text, useState, useInput, run, exit } from "perry/tui";

run(() => {
    const [n, setN] = useState(0);

    useInput((s: string) => {
        if (s === "+") setN(n + 1);
        if (s === "-") setN(n - 1);
        if (s === "q") exit();
    });

    return Box([Text("count: " + n)]);
});
```

Compile and run:

```bash
perry compile app.ts -o app && ./app
```

The component closure is called every render. Hooks (`useState`/`useInput`/etc.) bind to a per-frame call-site index so the second render's `useState(0)` at the same position reads back what the first render wrote — same model as React. The run loop re-renders when any state setter is called and idles between renders.

## Mental Model

Perry's TUI uses the same authoring model as ink:

- **Components are functions** that return a widget tree. The function is called every render; the tree it returns is diffed against the previous frame's tree and only changed terminal cells get rewritten.
- **State lives in hooks** (`useState`, `useRef`, `useMemo`). A change triggers a re-render automatically.
- **Layout uses flexbox** (powered by [Taffy](https://github.com/DioxusLabs/taffy)) — `flexDirection: "row" | "column"`, `gap`, `padding`, `justifyContent`, `alignItems`, `flexGrow`, etc.

If you've used ink, the only real difference at the surface is the **factory call form** — `Box({…opts}, [children])` instead of `<Box>…</Box>` JSX. JSX works for user-defined component functions today (`<App />` calls `App(props)`), but the `<Box>` / `<Text>` intrinsics still need the function-call form until a compile-time JSX→intrinsic rewriter lands.

## Architecture in one paragraph

`run(component)` enters the alt screen, enables raw mode on stdin, spawns a reader thread, and loops: take a nonblocking Turnloop I/O turn on native targets, then advance Perry's existing event pump → clear the previous dirty flag and reset the hook index → call the component closure → diff and flush the widget tree → drain pending keypresses → if any state changed, immediately re-render; else idle 16 ms. The I/O turn and pump advance network completions, promise jobs, timers and registered stdlib completions without requiring keyboard input. Both run outside component construction. Updates made during a frame or input dispatch remain dirty for the next iteration. Exit requests are checked after pumping and before dispatch/idle so an async callback can stop the loop without constructing another frame. On normal exit, raw mode is restored and the alternate screen is left.

Widget handles key a hash-indexed registry, so looking one up is average O(1) however many widgets exist; `lookup` still copies the node, so its cost follows the node's text or child count. A handle stays valid for the rest of the process: the registry never reclaims nodes.

## Unix input reader lifetime

On macOS and Linux, leaving `run()` cancels and joins its input reader before restoring terminal settings. Stopping does not require another keystroke, and the reader does not hold stdin or consume subsequent input. Pending TUI bytes are discarded at shutdown. The reader reads the input file descriptor without Rust stdin buffering or changes to its shared file-status flags; TUI owns stdin exclusively while it is active.

Enabling input again starts a fresh reader after shutdown or EOF and saves that session's terminal settings. This guarantees the reader's lifecycle only: repeated `run()` calls still require separate reset semantics for the exit flag, hooks, focus and handlers. Windows reader cancellation and uncaught-exception/process-abort recovery are unchanged.

## Headless mode

Set `PERRY_TUI_HEADLESS=<cols>x<rows>` and `run()` never touches the terminal: no alternate screen, no raw mode, no input reader, no ANSI output. The program paints into a grid of that size, and when it stops it prints the final grid to stdout as plain text, one line per row with trailing blanks trimmed. Wide glyphs print once. Styles and colors are not part of the dump.

`PERRY_TUI_INPUT` scripts the keys. The value is decoded with `\n`, `\r`, `\t`, `\e` (ESC), `\\` and `\xHH`; any other byte is literal. Each key (an arrow such as `\e[A` counts as one) is delivered to `useInput` on its own frame, so a handler sees the state the previous key produced.

```bash
PERRY_TUI_HEADLESS=20x3 PERRY_TUI_INPUT='++\e[Aq' ./app
```

The run ends when `exit()` is called, or when the script is exhausted and no state is dirty. Headless mode does not wait for timers or I/O that are still pending at that point. A malformed `PERRY_TUI_HEADLESS` value is ignored and the normal terminal path runs. Only the compiled program reads either variable; the compiler never does, so they are not build-cache inputs.

## What's next

- [Widgets](widgets.md) — `Box`, `Text`, `Input`, `List`, `Select`, `Spinner`, `ProgressBar`, `Table`, `Tabs`, and the per-widget style props.
- [Hooks](hooks.md) — `useState`, `useEffect`, `useMemo`, `useRef`, `useApp`, `useStdout`, `useFocus`, `useInput`.
- [Examples](examples.md) — counter, chat REPL, file picker, log viewer.
