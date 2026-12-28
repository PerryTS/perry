# Windows and dialogs

How to open a second window, ask for a file, and show a message.

## Windows {#windows}

```typescript
{{#include ../../examples/ui/multi_window/snippets.ts:create}}
```

```typescript
{{#include ../../examples/ui/multi_window/snippets.ts:methods}}
```

On iOS and Android such a window appears as a panel over the app, and on the web as a box inside the page.

### Window options {#window-options}

The main window takes these in `App({ ... })`. They have an effect on macOS, Windows and Linux:

```typescript
{{#include ../../examples/ui/multi_window/snippets.ts:app-config}}
```

| Option | Values | Meaning |
|---|---|---|
| `frameless` | `true` | No title bar and no border. |
| `level` | `"normal"`, `"floating"`, `"statusBar"`, `"modal"` | Stay above other windows. Linux decides for itself. |
| `transparent` | `true` | The desktop shows through. |
| `vibrancy` | `"sidebar"`, `"menu"`, `"popover"`, `"sheet"`, `"hudWindow"`, `"titlebar"`, `"tooltip"` and more of the macOS materials | A translucent background. Windows needs Windows 11 22H2; Linux only makes it a little transparent. |
| `activationPolicy` | `"regular"`, `"accessory"`, `"background"` | `"accessory"`: no icon in the Dock or taskbar. `"background"`: also not in the app switcher. |

With `"accessory"` and `"background"` the main window is not shown at the start; open one yourself, for example from
the [tray icon](menus.md#tray). `appSetActivationPolicy(policy)` changes it later but does not show that window.

## Files {#files}

All file dialogs are **callback-based**. The callback receives an empty string
when the user cancels, and on the systems that have no such dialog. With
`--target web-legacy`, a cancelled dialog does not run the callback.

On Android the callback of `openFileDialog` receives the text of the file
instead of a path, so an empty file looks like a cancelled dialog. Android has
no folder picker: `openFolderDialog` does the same as `openFileDialog` there.

### Open a file

```typescript
{{#include ../../examples/ui/dialogs/snippets.ts:open-file}}
```

On the web target the callback receives only the file's name, since a page
cannot read a path. `openFileDialogData(accept, callback)` delivers the name and
the contents as a base64 `data:` URL, ready for an upload request; `accept`
filters the picker (`"image/*"`, `".pdf"`, or `""` for any file).

| Outcome | `name` | `dataUrl` |
|---|---|---|
| picked | file name | `data:…;base64,…`, also for an empty file |
| cancelled | `""` | `""` |
| could not be read | file name | `""` |
| native backend | `""` | `""` |

Native backends open no dialog and report a cancelled one before the call
returns; read the path from `openFileDialog` instead. On HarmonyOS the call does
nothing, as `openFileDialog` does.

The page keeps every `dataUrl` it receives, about 1.4 times the file's size, in
memory until it is closed, and `JSON.stringify` of it, as below, keeps a second
copy. A file whose `dataUrl` does not fit in one string (above about 384 MB in
Chrome) arrives as `(name, "")`, like one that cannot be read. Use it for photos
and documents, not for large files.

Call it from a user gesture such as a button press: the callback may never run
without one, or when the reader cancels in a browser without the `cancel` event.

```typescript,no-test
openFileDialogData("image/*", (name: string, dataUrl: string) => {
  if (dataUrl === "") return;
  fetch("/api/photos", { method: "POST", body: JSON.stringify({ name, dataUrl }) });
});
```

### Choose a folder

```typescript
{{#include ../../examples/ui/dialogs/snippets.ts:open-folder}}
```

### Save a file

```typescript
{{#include ../../examples/ui/dialogs/snippets.ts:save-file}}
```

`saveFileDialog(callback, defaultName, extension)` pre-fills the name field
with `defaultName.<extension>`.

## Alert

Display a native alert dialog:

```typescript
{{#include ../../examples/ui/dialogs/snippets.ts:alert}}
```

`alert(title, message)` shows a modal alert with an OK button.

## Alert with Buttons

```typescript
{{#include ../../examples/ui/dialogs/snippets.ts:alert-with-buttons}}
```

`alertWithButtons(title, message, buttons, callback)` invokes the callback
with the 0-based index of the button the user clicked. On Windows and Linux,
closing the alert another way counts as its last button, so put the label that
changes nothing last and act only on the index of another one. Windows writes its own
labels (OK, Cancel, Yes, No) and shows at most three buttons.

## Sheets

Sheets are modal panels attached to a window. Build the body, hand it (with a
size) to `sheetCreate`, then `sheetPresent` it. To dismiss programmatically,
keep the handle around and call `sheetDismiss(handle)`:

```typescript
{{#include ../../examples/ui/dialogs/snippets.ts:sheet}}
```

## Toasts

`showToast(message)` shows a message for about 2.5 seconds without taking the
pointer. Messages show one after another, over the window. On iOS, tvOS, visionOS
and Linux, the ones that come before the first window wait for it. On macOS and
Windows they show over the screen while there is no window. Android and HarmonyOS show the toast of the system, with its own
duration.

## Platform Notes

| Dialog | macOS | iOS | Android | Windows | Linux | Web |
|--------|-------|-----|---------|---------|-------|-----|
| File Open | NSOpenPanel | — | `ACTION_OPEN_DOCUMENT` | IFileOpenDialog | GtkFileChooserDialog | `<input type="file">` |
| File Save | NSSavePanel | — | — | IFileSaveDialog | GtkFileChooserDialog | `prompt()` for a name |
| Folder | NSOpenPanel | — | the file picker | IFileOpenDialog | GtkFileChooserDialog | `<input type="file" webkitdirectory>` |
| Alert | NSAlert | UIAlertController | AlertDialog | MessageBoxW | MessageDialog | `<dialog>` |
| Sheet | NSSheet | Modal VC | Dialog | Modal Dialog | Modal Window | `<dialog>` |

## Complete Example: minimal text editor

A real program that wires `openFileDialog` and `saveFileDialog` into a
state-bound `TextField`:

```typescript
{{#include ../../examples/ui/dialogs/text_editor.ts}}
```
