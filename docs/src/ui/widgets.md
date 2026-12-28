# Widgets

Perry provides native widgets that map to each platform's native controls.
Every example on this page is a real runnable program verified by CI
(`scripts/test/run_doc_tests.sh`) — the snippet you read is the same source that's
compiled and launched.

Most widget operations use **free functions**. A widget is a 64-bit opaque
handle; pass it into helpers like `textSetFontSize(widget, 18)` rather than
calling `widget.setFontSize(18)`. The small method surface declared by
`WidgetMethods` is cross-backend too: it includes animations plus
`parent.addChild(child)` and `parent.removeAllChildren()` compatibility aliases
for `widgetAddChild` and `widgetClearChildren`.

## Text

Displays read-only text.

```typescript,no-test
{{#include ../../examples/ui/widgets/text.ts}}
```

Color is RGBA with each channel in `[0.0, 1.0]` — divide a hex byte by 255
(`0x33 / 255 ≈ 0.2`).

**Helpers:** `textSetString`, `textSetFontSize`, `textSetFontWeight`,
`textSetFontFamily`, `textSetColor`, `textSetWraps`, `textSetSelectable`.

Text widgets inside template literals with `state.value` update automatically
— perry detects the state read and rewires the widget to re-render on change.
See [State Management](state.md).

## Button

A clickable button.

```typescript,no-test
{{#include ../../examples/ui/widgets/button.ts}}
```

**Helpers:** `buttonSetTitle`, `buttonSetBordered`, `buttonSetImage`
(SF Symbol name and optional point size on Apple platforms), `buttonSetImagePosition`,
`buttonSetContentTintColor`, `buttonSetTextColor`, `widgetSetEnabled`.
On macOS, `buttonSetFontFamily(button, "Menlo")` changes the title font while
retaining its size and weight; it also works after `buttonSetTextColor`.

Pass a point size for compact icon buttons, for example
`buttonSetImage(copyButton, "doc.on.doc", 14)` inside a 32pt control.

## TextField

An editable single-line text input.

```typescript,no-test
{{#include ../../examples/ui/widgets/textfield.ts}}
```

`TextField(placeholder, onChange)` fires `onChange` as the user types. Pair
with `stateBindTextfield(state, field)` for two-way binding so programmatic
`state.set(…)` also updates the visible text.

**Helpers:** `textfieldSetString`, `textfieldSetFontSize`,
`textfieldSetTextColor`, `textfieldSetBackgroundColor`,
`textfieldSetBorderless`, `textfieldSetOnSubmit`, `textfieldSetOnFocus`,
`textfieldSetNextKeyView`.

On macOS, `textfieldSetSelectionRange(field, start, end)` sets the selected
UTF-16 range. Equal offsets place the cursor without selecting text. Call it
before the field gains focus to replace AppKit's initial select-all behavior,
or while the field is focused to change the current selection. Offsets are
clamped to the text length. `textfieldGetSelectionStart` and
`textfieldGetSelectionEnd` read the current selection (or a range queued for
the next focus).

For a prefilled field, set the text first, then place the cursor at its end:

```typescript,no-test
textfieldSetString(field, savedValue);
textfieldSetSelectionRange(field, savedValue.length, savedValue.length);
```

On the web target, `textfieldSetInputType(field, type)` sets the field's HTML
input type so phones show the matching keyboard: `"tel"` for a phone number,
`"email"`, `"number"`, `"url"` or `"search"`; `"text"` restores the default.
Any other value makes the field `"text"`, as HTML does for a type it does not
know, so the field stays a single-line text input. Use `SecureField` for
passwords. Native backends accept the call and leave the field unchanged.

```typescript,no-test
const phone = TextField("Phone", (value: string) => {});
textfieldSetInputType(phone, "tel");
```

## SecureField

A password input — identical signature to `TextField`, but text is masked.

```typescript,no-test
{{#include ../../examples/ui/widgets/secure_field.ts}}
```

## Toggle

A boolean on/off switch.

```typescript,no-test
{{#include ../../examples/ui/widgets/toggle.ts}}
```

## Slider

A numeric slider.

```typescript,no-test
{{#include ../../examples/ui/widgets/slider.ts}}
```

`Slider(min, max, onChange)` — `onChange` fires on every drag. Use
`stateBindSlider(state, slider)` for two-way binding.

## Picker

A dropdown selection control. Items are added with `pickerAddItem`.

```typescript,no-test
{{#include ../../examples/ui/widgets/picker.ts}}
```

## WheelPicker

A wheel-style selector for long sequential lists such as hours, minutes, or
quantities. It uses `UIPickerView` on iOS/visionOS, `NumberPicker` on Android,
and the platform's scroll-capable selection control on desktop and web.

```typescript,no-test
import { WheelPicker, wheelPickerAddItem } from "perry/ui";

const hours = WheelPicker((index) => console.log("hour:", index));
for (let hour = 0; hour < 24; hour++) {
  wheelPickerAddItem(hours, hour.toString().padStart(2, "0"));
}
```

## RadioGroup

Radio buttons for a short list where every choice should stay visible. It
takes Picker's API: items are added with `radioGroupAddItem`, and `onChange`
receives the chosen index. The web target renders a `<fieldset>` of radio
buttons, which `widgetSetAccessibilityLabel` names; native backends show a
Picker, and visionOS its wheel picker.

```typescript,no-test
import { RadioGroup, radioGroupAddItem } from "perry/ui";

const urgency = RadioGroup((index) => console.log("urgency:", index));
radioGroupAddItem(urgency, "Today");
radioGroupAddItem(urgency, "This week");
radioGroupAddItem(urgency, "Any time");
```

- `radioGroupGetSelected` returns -1 on the web and Windows until something is
  chosen. The other native targets report the first item, 0, once they have items.
- tvOS never calls `onChange`, and HarmonyOS shows no added items.
- On macOS two items cannot share a title: the later one replaces the earlier.

## ImageFile / ImageSymbol

Two distinct constructors:

- `ImageFile(path)` — image from a file path
- `ImageSymbol(name)` — SF Symbol glyph name on macOS and iOS. On the web target it draws
  `symbols/<name>.svg` from beside the page, tinted by `imageSetTint`; the app ships those files
  (see [WebAssembly / Web](../platforms/wasm.md#symbols)).

```typescript,no-test
{{#include ../../examples/ui/widgets/image_symbol.ts}}
```

On macOS, iOS, tvOS, visionOS, Linux and Windows, a relative path is looked up in the resources of
the app bundle (Apple platforms), then beside the executable, and then in the working directory.
The same rule holds for the other files that a program names by path: the images of a canvas, of an
`ImageGallery` and of the tray, and, on macOS and Linux, the app icon.

Use `widgetSetWidth(img, N)` / `widgetSetHeight(img, N)` to size the image.

## ProgressView

An indeterminate or determinate progress indicator.

```typescript,no-test
{{#include ../../examples/ui/widgets/progressview.ts}}
```

## TextArea

A multi-line text input. Same `(placeholder, onChange)` signature as
`TextField` but renders as a multi-line box.

```typescript,no-test
{{#include ../../examples/ui/widgets/textarea.ts}}
```

**Helpers:** `textareaSetString`.

## Sections

Group controls into labelled sections. Perry has no `Form()` widget — use a
`VStack` of `Section(title)`s and attach children via `widgetAddChild`.

```typescript,no-test
{{#include ../../examples/ui/widgets/sections.ts}}
```

`Disclosure(title)` is a section the reader can collapse: the title is always
shown, and the children attached with `widgetAddChild` show when it is
expanded. The web target renders `<details>`/`<summary>`, collapsed at first.
Native backends show `Section(title)`, always expanded, with no control to
collapse it and with the limits of `Section`:

- macOS: the children are not laid out and overlap, and `widgetReorderChild` and
  `widgetClearChildren` do nothing.
- iOS, tvOS, visionOS and Android: the title is the first child, so
  `widgetReorderChild` counts it and `widgetClearChildren` removes it.
- GTK4: `widgetReorderChild` does nothing.
- watchOS: the title is not drawn.

```typescript,no-test
import { Disclosure, Text, widgetAddChild } from "perry/ui";

const more = Disclosure("More details");
widgetAddChild(more, Text("Bring gloves and a raincoat."));
```

## Mobile widgets (issue #553)

### BottomNavigation

5-tab bottom bar with icon + label + badge per tab. `onSelect(index)`
fires when the user taps; `bottomNavSetSelected` is the programmatic
counterpart and does NOT fire `onSelect`. The first tab is selected until
one of the two happens.

```typescript,no-test
import {
  BottomNavigation,
  bottomNavAddItem,
  bottomNavSetBadge,
} from "perry/ui";

const bar = BottomNavigation((index) => {
  console.log("tab:", index);
});
bottomNavAddItem(bar, "house", "Home");
bottomNavAddItem(bar, "magnifyingglass", "Search");
bottomNavAddItem(bar, "bell", "Activity");
bottomNavSetBadge(bar, 2, "5");
```

iOS, tvOS and visionOS use `UITabBar`; macOS, GTK4, Android and Windows draw
the bar from plain views. On Windows a tab has no icon, its badge goes after the
label, and `bottomNavSetTintColor` has no effect. watchOS has no bar.

### ImageGallery

Swipeable, paging carousel of images. Local file paths load
synchronously; HTTP/HTTPS URLs are fetched on a background queue and
applied on the main thread.

```typescript,no-test
import { ImageGallery, imageGalleryAddImage } from "perry/ui";

const gallery = ImageGallery((idx) => console.log("page:", idx));
imageGalleryAddImage(gallery, "/photos/01.jpg", "Hero shot");
imageGalleryAddImage(gallery, "https://cdn.example/photo2.jpg", "Wide angle");
```

The callback gets the index of the page after the user turns to another one, or
after `imageGallerySetIndex` does. A jump does not report the pages it passes.

Real on macOS (`NSScrollView`), iOS and visionOS (`UIScrollView` paging), Android
(`HorizontalScrollView`), GTK4 (`GtkScrolledWindow` + `GtkPicture`). Android and
GTK4 show local files only, and Android reports `imageGallerySetIndex` but not a
swipe. Stub on Windows, tvOS, watchOS.

### Pull-to-refresh

Available on `ScrollView` and `LazyVStack`. The `onPull` callback fires
once when the user pulls past the threshold; call
`scrollviewEndRefreshing` (or `lazyvstackEndRefreshing`) when your async
fetch settles to dismiss the spinner.

```typescript,no-test
import {
  ScrollView,
  scrollviewSetRefreshControl,
  scrollviewEndRefreshing,
} from "perry/ui";

const scroll = ScrollView();
scrollviewSetRefreshControl(scroll, async () => {
  await refreshFeed();
  scrollviewEndRefreshing(scroll);
});
```

Real on iOS (`UIRefreshControl`). The macOS / Android / GTK4 / Windows
desktops have no native pull-to-refresh idiom — they're documented
no-ops.

### Infinite scroll (`onScrollEnd`)

Fires once when the user scrolls past `thresholdPx` (or `thresholdItems`
for `LazyVStack`) from the bottom; re-arms after the user scrolls back
up past the threshold so a single fetch is queued at a time.
On macOS, iOS, tvOS, visionOS, Android and the web a `LazyVStack` also re-arms when `lazyvstackUpdate`
adds rows, so a list shorter than the screen keeps loading pages.

```typescript,no-test
import { ScrollView, scrollviewSetScrollEndCallback } from "perry/ui";

const scroll = ScrollView();
scrollviewSetScrollEndCallback(
  scroll,
  () => loadMore(),
  200, // threshold in pixels from the bottom
);
```

Real on every platform that has a scroll view: macOS
(`NSViewBoundsDidChangeNotification`), iOS, tvOS and visionOS
(`UIScrollViewDelegate.scrollViewDidScroll`), Android
(`View.OnScrollChangeListener`), GTK4 (`GtkAdjustment::value-changed`),
Windows (`WM_VSCROLL` / `WM_MOUSEWHEEL`).

## Platform-specific widgets

These exist only on specific platforms and aren't verified by the
cross-platform doc-tests:

- **`Table(rows, cols, renderer)`** — macOS only. Now supports
  `tableSetSortColumn`, `tableSetFilterText`, and multi-select since
  v0.5.636 (#473).
- **`QRCode(data, size)`** — macOS only. Renders a QR code.
- **`Canvas(width, height, draw)`** — all desktop platforms. A drawing
  surface; see [Canvas](canvas.md).
- **`CameraView()`** — iOS only (other platforms planned). See
  [Camera](camera.md).

### Combobox (issue #475)

Editable text field with a filterable dropdown of suggestions. macOS
uses `NSComboBox` with as-you-type completion; other platforms stub the
FFI today (the field falls back to a plain editable field).

```typescript,no-test
import { Combobox, comboboxAddItem, comboboxGetValue } from "perry/ui";

const combo = Combobox("", (v) => console.log("picked:", v));
comboboxAddItem(combo, "apple");
comboboxAddItem(combo, "apricot");
comboboxAddItem(combo, "avocado");
```

### TreeView / Outline (issue #480)

Hierarchical disclosure list. Build the topology bottom-up via `TreeNode`
+ `treeNodeAddChild`, then mount it via `TreeView`. The root starts open, and
`treeViewCollapseAll` closes every node below it. macOS uses `NSOutlineView`,
which does not show the root itself; Windows uses `SysTreeView32`, GTK4
`GtkTreeView`, iOS and visionOS `UITableView`, and Android `ListView`. tvOS and
watchOS stub.

```typescript,no-test
import { TreeNode, treeNodeAddChild, TreeView } from "perry/ui";

const dox = TreeNode("docs", "Documents");
treeNodeAddChild(dox, TreeNode("doc-1", "Resume.pdf"));
treeNodeAddChild(dox, TreeNode("doc-2", "Cover Letter.pdf"));
const root = TreeNode("root", "Files");
treeNodeAddChild(root, dox);
const tree = TreeView(root, (id) => console.log("selected:", id));
```

### Calendar (issue #481)

Month-grid date picker. macOS uses `NSDatePicker` in graphical style, iOS and
visionOS `UIDatePicker` (`.inline`), Windows `SysMonthCal32`, GTK4
`GtkCalendar`, and Android `android.widget.CalendarView`. tvOS and watchOS
stub. Years are Gregorian whatever calendar the user prefers. `onChange` receives the selected date as an ISO
`yyyy-MM-dd` string.

```typescript,no-test
import { Calendar, calendarGetSelectedDate } from "perry/ui";

const cal = Calendar(2026, 5, (iso) => console.log("date:", iso));
```

### DatePicker (issue #4772)

Compact field-style date picker — the space-saving complement to the
month-grid `Calendar`. Each platform uses its native compact date control:
macOS `NSDatePicker` (text-field-and-stepper), iOS / visionOS
`UIDatePicker` (`.compact`), Windows `SysDateTimePick32`, Android
`android.widget.DatePicker`. GTK4 has no native compact date field, so it
reuses `GtkCalendar`; the web target uses `<input type="date">`; tvOS / watchOS
stub. `onChange` receives the selected
date as an ISO `yyyy-MM-dd` string.

```typescript,no-test
import { DatePicker, datePickerGetSelectedDate } from "perry/ui";

const picker = DatePicker(2026, 5, (iso) => console.log("date:", iso));
```

### Chart (issue #474)

A line, bar or pie chart of one series, with an optional title. `kind` is
`0=line`, `1=bar`, `2=pie`. The chart fits the size of its view. Give bars and
slices positive values: on macOS, iOS, tvOS, visionOS, Windows and GTK4 any
other has none, and the labels of the points are not drawn. Android draws the
labels. watchOS has no charts.

```typescript,no-test
import { Chart, chartAddDataPoint, chartSetTitle } from "perry/ui";

const chart = Chart(0, 600, 400);
chartSetTitle(chart, "Visits");
chartAddDataPoint(chart, "Mon", 12);
chartAddDataPoint(chart, "Tue", 18);
chartAddDataPoint(chart, "Wed", 9);
```

### Command palette (issue #477)

⌘K-style command launcher. It lists the commands whose label or subtitle
contains the query; Return runs the first one or, on Windows, the selected one,
and Escape closes it. macOS shows a floating `NSPanel`, Windows a popup window
and GTK4 a modal window; other platforms stub. Bind `commandPaletteShow()` to ⌘K via
`addKeyboardShortcut` to wire the default hotkey.

```typescript,no-test
import {
  commandPaletteRegister,
  commandPaletteShow,
} from "perry/ui";

commandPaletteRegister("save", "Save", "⌘S", () => save());
commandPaletteRegister("export", "Export PDF", "", () => exportPdf());
// then:
commandPaletteShow();
```

### MapView (issue #517)

Wraps `MKMapView` on macOS / iOS / visionOS / tvOS, `libshumate` on GTK4,
Google Maps SDK on Android (requires API key in `AndroidManifest.xml`), the
SwiftUI `Map` view on watchOS, and the native Windows `MapControl` in a XAML
Island. On Windows, obtain a Bing Maps key as described in Microsoft's
[maps authentication guide](https://learn.microsoft.com/windows/uwp/maps-and-location/authentication-key),
then set `PERRY_MAP_SERVICE_TOKEN` (or the legacy `PERRY_BING_MAPS_KEY` alias)
before launching the app. The token is read when each MapView is created and
assigned to `MapControl.MapServiceToken`.

```typescript,no-test
import {
  MapView,
  mapViewSetRegion,
  mapViewAddPin,
  mapViewSetMapType,
} from "perry/ui";

const map = MapView(800, 600);
mapViewSetRegion(map, 37.7749, -122.4194, 0.05, 0.05);
mapViewAddPin(map, 37.7749, -122.4194, "San Francisco");
mapViewSetMapType(map, 1); // 0=standard, 1=satellite, 2=hybrid
```

### PdfView (issue #516)

Native PDF rendering uses PDFKit on macOS / iOS / visionOS and
`Windows.Data.Pdf` with a GDI+ page surface on Windows. `pdfViewLoadFile`
returns 1 on success, 0 on failure. Page navigation and zoom redraw real
document pixels on both backends.

```typescript,no-test
import {
  PdfView,
  pdfViewLoadFile,
  pdfViewGetPageCount,
} from "perry/ui";

const pdf = PdfView(800, 600);
if (pdfViewLoadFile(pdf, "/tmp/report.pdf")) {
  console.log("pages:", pdfViewGetPageCount(pdf));
}
```

### RichTextEditor (issue #478)

Plain text and HTML cover persistence; `richTextToggleBold` /
`ToggleItalic` / `ToggleUnderline` format the selection. On Windows and Linux
the HTML carries only the text and its lines, not the styles.

```typescript,no-test
import {
  RichTextEditor,
  richTextSetHtml,
  richTextGetHtml,
  richTextToggleBold,
} from "perry/ui";

const editor = RichTextEditor(600, 400, (text) => console.log(text));
richTextSetHtml(editor, "<p>Hello <b>world</b></p>");
richTextToggleBold(editor);
```

On Apple platforms the system reads the HTML with WebKit, which can load the
images and styles it refers to. Do not pass `richTextSetHtml` HTML you do not
trust.

### Rich tooltip (issue #479)

`widgetSetRichTooltip(widget, content, hoverDelayMs)` — like
`widgetSetTooltip` but the tooltip content is itself a Perry widget.
macOS, Windows and Linux show it under the widget after `hoverDelayMs`
(500 when 0 or less). iOS and visionOS show it over a press of that duration,
and Android over a long press. tvOS, watchOS and the web do nothing. For
plain-text tooltips with VoiceOver / a11y support, prefer the simpler
`widgetSetTooltip`.

### WebView (issue #658)

`WebView({ url, allowedDomains?, onShouldNavigate?, ... })` embeds a
real browser engine — `WKWebView` on Apple, `WebView2` on Windows,
`WebKitGTK 6.0` on Linux, `android.webkit.WebView` on Android,
sandboxed `<iframe>` on web. See [WebView](webview.md) for the full
OAuth / callback-interception pattern and the per-platform notes.

These are linked from their own pages where richer examples exist.

## Label

`Label(text, field)` captions a form field. On the web target it is a
`<label for>` bound to the field (or to the first input, textarea or select
inside a composite widget such as a `Toggle`), so tapping the caption focuses
the field and a screen reader announces the caption as the field's name. Two
`Label`s for one field are read together in document order, and
`widgetSetAccessibilityLabel` wins over any `Label`, whichever is set first. Native
backends show `text` as a `Text` and give the field that name, replacing one set
before; tapping the caption does not focus the field. On Windows and HarmonyOS it
is only a `Text`.

```typescript,no-test
const phone = TextField("0912 345 678", (value: string) => {});
VStack(4, [Label("Phone", phone), phone]);
```

## Common widget helpers

Every widget handle accepts these:

| Helper | Description |
|---|---|
| `widgetSetWidth(w, n)` / `widgetSetHeight(w, n)` | Explicit size in points |
| `widgetSetMaxWidth(w, n)` | Responsive centered width cap, including padding (macOS and Web; no-op elsewhere) |
| `widgetSetBackgroundColor(w, r, g, b, a)` | RGBA in [0, 1] |
| `setCornerRadius(w, r)` | Rounded corners in points |
| `widgetSetOpacity(w, alpha)` | Opacity in [0, 1] |
| `widgetSetEnabled(w, flag)` | `0` disables, `1` enables |
| `widgetSetHidden(w, flag)` | `0` visible, `1` hidden |
| `widgetSetTooltip(w, text)` | Tooltip on hover (desktop and web) |
| `widgetSetAccessibilityLabel(w, text)` | Name a screen reader announces for a control, not a layout container (web `aria-label`; `accessibilityLabel` on Apple targets; content description on Android, where it replaces a text field's value: use `Label`; GTK4 accessible label; no-op on Windows and HarmonyOS) |
| `widgetSetAccessibilityRole(w, role)` | The role a screen reader reports: `"button"`, `"link"`, `"image"`, `"text"`, `"textfield"`, `"checkbox"`, `"radio"`, `"slider"`, `"list"` or `"group"`; any other string is ignored, as is `"text"` on web. iOS has no trait for `"textfield"` or `"slider"`, which do nothing there, and reports `"radio"` as a button; Android reports `"link"` as a button (macOS, iOS, tvOS, visionOS, Android and web-runtime; no-op elsewhere) |
| `widgetSetAccessibilityValue(w, text)` | The value a screen reader reads, such as "3 of 5" (macOS, iOS, tvOS, visionOS, Android and web-runtime; no-op elsewhere) |
| `widgetSetAccessibilityHint(w, text)` | The hint a screen reader reads after the name (macOS, iOS, tvOS, visionOS, Android and web-runtime; no-op elsewhere) |
| `widgetSetAccessibilityHidden(w, hidden)` | `1` hides a widget from screen readers while it stays on screen, `0` shows it again (macOS, iOS, tvOS, visionOS, Android and web-runtime; no-op elsewhere) |
| `widgetSetAccessibilityIdentifier(w, id)` | The identifier UI automation finds the widget by, `data-testid` on web (macOS, iOS, tvOS, visionOS, Android and web-runtime; no-op elsewhere) |
| `accessibilityAnnounce(text)` | Have the screen reader speak `text` without moving focus; Android drops one made before the app is on screen (macOS, iOS, tvOS, visionOS, Android and web-runtime; no-op elsewhere) |
| `widgetSetOnClick(w, cb)` | Click handler |
| `widgetSetOnHover(w, cb)` | Hover enter/leave (desktop and web) |
| `widgetSetOnDoubleClick(w, cb)` | Double-click handler |
| `setPadding(w, value)` / `setPadding(w, top, left, bottom, right)` | Padding around contents |
| `widgetSetBorderColor(w, r, g, b, a)` / `widgetSetBorderWidth(w, n)` | Border |
| `widgetAddChild(parent, child)` | Attach a child to a container |
| `widgetSetContextMenu(w, menu)` | Right-click menu |

See [Styling](styling.md) and [Events](state.md#events) for deeper coverage.

## Next Steps

- [Layout](layout.md) — Arranging widgets with stacks and containers
- [Styling](styling.md) — Colors, fonts, borders
- [State Management](state.md) — Reactive bindings
