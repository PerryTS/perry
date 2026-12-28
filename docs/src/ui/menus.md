# Menus and tray icon

Menus at the top of the window, menus on a right click, a toolbar, and an icon next to the clock. They are for
desktop apps; the [table](#platform-notes) shows what phones have.

The menu API is **handle-based** and free-function: build menus with
`menuCreate()`, fill them with `menuAddItem` / `menuAddItemWithShortcut`, and
attach them with `menuBarAddMenu(bar, title, menu)`. Submenus go through
`menuAddSubmenu(parent, title, submenu)`.

## Menu Bar

```typescript
{{#include ../../examples/ui/menus/snippets.ts:menubar}}
```

### Menu Bar Functions

| Function | Description |
|----------|-------------|
| `menuBarCreate()` | Create a new (empty) menu bar |
| `menuCreate()` | Create a new menu — used as a child of the bar or as a submenu |
| `menuBarAddMenu(bar, title, menu)` | Attach a top-level menu under `title` |
| `menuAddItem(menu, label, callback)` | Append an item without a shortcut |
| `menuAddItemWithShortcut(menu, label, shortcut, callback)` | Append an item with a keyboard shortcut |
| `menuAddSeparator(menu)` | Append a horizontal separator line |
| `menuAddSubmenu(parent, title, submenu)` | Nest a previously-created menu under a label |
| `menuBarAttach(bar)` | Install the bar as the application's main menu |

### Keyboard Shortcuts

The third argument to `menuAddItemWithShortcut` is the shortcut key:

| Shortcut | macOS | Other |
|----------|-------|-------|
| `"n"` | Cmd+N | Ctrl+N |
| `"S"` | Cmd+Shift+S | Ctrl+Shift+S |
| `"+"` | Cmd++ | Ctrl++ |
| `"Cmd+Option+N"` | Cmd+Option+N | Ctrl+Alt+N |

Uppercase letters imply Shift when the key stands alone. `Cmd` is the Control key
outside Apple systems, and an item whose shortcut names an unknown modifier has no
shortcut. A shortcut works while its menu is in the attached menu
bar; in a context menu it is only a label. On Windows a symbol takes the modifiers that
the keyboard layout needs to type it: with a US layout, `"+"` is Ctrl+Shift+=.

Android has no menu bar, and its context menus omit the items that
`menuAddItemWithShortcut` adds. Use `menuAddItem` there.

## Context Menus

Right-click menus are attached to widgets via `widgetSetContextMenu(widget, menu)`.
Build the menu the same way as a menu-bar entry, then bind it:

```typescript
{{#include ../../examples/ui/menus/snippets.ts:context-menu}}
```

## Toolbar

Add a toolbar to a window. `toolbarAddItem` takes an *identifier* and a *label*,
the text of the button. A toolbar has one item for each identifier: a later one
with the same is ignored.

```typescript
{{#include ../../examples/ui/menus/snippets.ts:toolbar}}
```

A window has one toolbar, and a toolbar is in one window: `toolbarAttach` moves
it. Call it before or after `App` and `setBody`.

## Platform Notes

| Platform | Menu Bar | Context Menu | Toolbar |
|----------|----------|-------------|---------|
| macOS | NSMenu | NSMenu | NSToolbar |
| iOS | UIMenuBuilder (iPad) | — | — |
| Windows | HMENU/SetMenu | TrackPopupMenu | Buttons above the content |
| Linux | GMenu/set_menubar | GtkPopoverMenu | HeaderBar |
| Android | — | PopupMenu on a long press | Buttons above the content |
| Web | DOM | DOM | DOM |

> **iOS**: an iPhone shows no menu bar, but its shortcuts work with a hardware
> keyboard. It has no toolbar either: use buttons and navigation patterns instead.

## Tray icon {#tray}

A small icon in the menu bar of macOS or in the notification area of Windows and Linux:

```typescript
{{#include ../../examples/ui/tray/snippets.ts:tray-basic}}
```

| Function | What it does |
|---|---|
| `trayCreate(path)` | A PNG file; also `.icns` on macOS and `.ico` on Windows. `""` shows a dot. |
| `traySetIcon(tray, path)`, `traySetTooltip(tray, text)` | |
| `trayAttachMenu(tray, menu)` | A menu made with `menuCreate`. You can change it later. |
| `trayOnClick(tray, callback)` | For the left button. |
| `trayDestroy(tray)` | Removes the icon. |

| | Left button | Right button |
|---|---|---|
| macOS | the menu; `trayOnClick` only without a menu | the menu |
| Windows, Linux | `trayOnClick` | the menu |

- **Windows:** call `trayCreate` after `App({...})`.
- **Linux:** GNOME shows the icon only with the `appindicator` extension. KDE, XFCE, Cinnamon and others show it.
- **Phones, watches, TVs and the web** have no tray: the calls do nothing.

For an app that lives only in the tray, set `activationPolicy: "accessory"`, see
[Window options](dialogs.md#window-options).
