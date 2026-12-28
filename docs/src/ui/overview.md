# Native UI

`perry/ui` makes apps with windows, buttons and lists out of TypeScript. The widgets are those of the system itself: AppKit on macOS, UIKit on iOS, GTK4 on Linux, Win32 on Windows, and HTML elements on the web.

```typescript
{{#include ../../examples/ui/overview/quickstart.ts}}
```

```bash
perry run app.ts
```

On macOS a compile makes `app.app`, an app with an icon and a name; see [macOS](../platforms/macos.md#name-and-icon).

## How a program is built

You create widgets with functions, put them into containers such as `VStack` (a column) and `HStack` (a row), and
give the outer one to `App`:

```typescript
{{#include ../../examples/ui/overview/snippets.ts:widget-tree}}
```

There is no HTML and no CSS. Other functions change a widget; the widget is always the first argument:

```typescript
{{#include ../../examples/ui/overview/snippets.ts:handle-modify}}
```

Call `App` once, at the end: it shows the window and runs until the user closes it.

## Options of App

| Option | What it does |
|---|---|
| `title`, `width`, `height` | The window |
| `body` | The widget inside it |
| `icon` | File with the icon |
| `windowState` | `"normal"`, `"maximized"` or `"fullscreen"` |
| `frameAutosaveName` | Remembers place and size, see below |
| `frameless`, `transparent`, `vibrancy`, `level` | How the window looks, see [Windows](dialogs.md#window-options) |
| `activationPolicy` | `"regular"`, `"accessory"` (no Dock icon) or `"background"` |

On phones, tablets, watches and TVs the app fills the screen, and only `body` matters.

### Remember the window {#remembering-the-window-frame}

With a name in `frameAutosaveName` the window opens where the user left it:

```typescript
{{#include ../../examples/ui/overview/frame-persistence.ts}}
```

What was saved wins over `width`, `height` and `windowState`. Use another name for each window. If the program moves to
another folder, it starts fresh. On Linux the system chooses the place, so only the size comes back.

### Start and end {#lifecycle-hooks}

```typescript
{{#include ../../examples/ui/overview/snippets.ts:lifecycle}}
```

These run on macOS, Windows, Linux, Android and the web, not on iOS, tvOS and visionOS.

## Where to go on

Start with [Widgets](widgets.md), [Layout](layout.md) and [State and events](state.md). Not every widget exists on
every platform: each page says where it works, and [Differences between platforms](semantics.md) lists what behaves
differently.
