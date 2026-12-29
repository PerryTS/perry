# More Widgets

Maps, charts, calendars and other widgets that some apps need. Not all of them exist on every system.
Where one is missing, the program still builds and the widget stays empty, with a warning in the
output. **On the web, a program that uses a missing one does not build.**

| Widget | macOS | iOS | visionOS | tvOS | watchOS | Android | Linux | Windows | Web |
|---|---|---|---|---|---|---|---|---|---|
| [`Table`](table.md) | yes | – | – | – | – | yes | – | yes | yes |
| [`WebView`](webview.md) | yes | yes | yes | – | – | yes | yes | yes | yes |
| [`CameraView`](camera.md) | – | yes | yes | – | – | yes | yes | – | yes |
| [`Canvas`](canvas.md) | yes | yes | yes | yes | – | yes | yes | yes | yes |
| `TabBar` | – | yes | yes | yes | – | yes | – | – | – |
| `BottomNavigation` | yes | yes | yes | yes | – | yes | yes | yes | – |
| `DatePicker` | yes | yes | yes | – | – | yes | yes | yes | yes |
| `Calendar` | yes | yes | yes | – | – | yes | yes | yes | – |
| `Combobox` | yes | yes | yes | – | – | yes | yes | yes | – |
| `TreeView` | yes | yes | yes | – | – | yes | yes | yes | – |
| `Chart` | yes | yes | yes | yes | – | yes | yes | yes | – |
| `MapView` | yes | yes | yes | yes | yes | yes | yes | yes | – |
| `ImageGallery` | yes | yes | yes | – | – | yes | yes | yes | – |
| `RichTextEditor` | yes | yes | yes | – | – | yes | yes | yes | – |
| `PdfView` | yes | yes | yes | – | – | – | – | yes | – |
| Command palette | yes | – | – | – | – | – | yes | yes | – |

HarmonyOS has a [list of its own](../platforms/harmonyos.md).

## TabBar

Tabs for the parts of a phone app, each with its own content:

```typescript,no-test
import { TabBar, tabbarAddTab, Text } from "perry/ui";

const tabs = TabBar((index) => console.log("tab:", index));
tabbarAddTab(tabs, "Home", Text("Home"));
tabbarAddTab(tabs, "Settings", Text("Settings"));
```

`tabbarSetSelected(tabs, index)` changes the tab.

## BottomNavigation

A bar with an icon, a label and a badge for each part of the app. `onSelect` runs when the user
taps, not when you call `bottomNavSetSelected`.

```typescript,no-test
import { BottomNavigation, bottomNavAddItem, bottomNavSetBadge } from "perry/ui";

const bar = BottomNavigation((index) => console.log("tab:", index));
bottomNavAddItem(bar, "house", "Home");
bottomNavAddItem(bar, "bell", "Activity");
bottomNavSetBadge(bar, 1, "5");
```

On Windows it shows no icons, and `bottomNavSetTintColor` does nothing.

## DatePicker and Calendar {#dates}

`DatePicker` is a small field and `Calendar` shows a whole month. Both take the year, the
month from 1 to 12 and a callback, which gets the chosen date as `yyyy-MM-dd`.

```typescript,no-test
import { Calendar, DatePicker } from "perry/ui";

const field = DatePicker(2030, 5, (date) => console.log(date));
const month = Calendar(2030, 5, (date) => console.log(date));
```

`datePickerSetDate(w, year, month, day)` and `datePickerGetSelectedDate(w)` change and read it;
`calendarSetDate` and `calendarGetSelectedDate` do the same for a calendar. On Linux both show a month.

## Combobox

A text field with suggestions:

```typescript,no-test
import { Combobox, comboboxAddItem } from "perry/ui";

const fruit = Combobox("", (value) => console.log(value));
comboboxAddItem(fruit, "apple");
comboboxAddItem(fruit, "apricot");
```

On tvOS it is a text field without suggestions.

## TreeView

A list with parts that open and close. Build the nodes first, then the view:

```typescript,no-test
import { TreeNode, treeNodeAddChild, TreeView } from "perry/ui";

const root = TreeNode("root", "Files");
const docs = TreeNode("docs", "Documents");
treeNodeAddChild(root, docs);
treeNodeAddChild(docs, TreeNode("doc-1", "Resume.pdf"));

const tree = TreeView(root, (id) => console.log("selected:", id));
```

`treeViewExpandAll` and `treeViewCollapseAll` open and close all nodes. macOS does not show the root.

## Chart

One series of values as a line (`0`), bars (`1`) or a pie (`2`):

```typescript,no-test
import { Chart, chartAddDataPoint, chartSetTitle } from "perry/ui";

const chart = Chart(1, 600, 400);
chartSetTitle(chart, "Visits");
chartAddDataPoint(chart, "Mon", 12);
chartAddDataPoint(chart, "Tue", 18);
```

Only Android draws the labels of the points. Bars and slices need positive values.

## MapView

```typescript,no-test
import { MapView, mapViewSetRegion, mapViewAddPin, mapViewSetMapType } from "perry/ui";

const map = MapView(800, 600);
mapViewSetRegion(map, 37.7749, -122.4194, 0.05, 0.05);
mapViewAddPin(map, 37.7749, -122.4194, "San Francisco");
mapViewSetMapType(map, 1);   // 0 map, 1 satellite, 2 both
```

| System | Map | What you need |
|---|---|---|
| Apple | Apple Maps | nothing |
| Linux | OpenStreetMap | nothing; the map type has no effect |
| Android | Google Maps | an API key in `AndroidManifest.xml` |
| Windows | Bing Maps | a [key](https://learn.microsoft.com/windows/uwp/maps-and-location/authentication-key) in `PERRY_MAP_SERVICE_TOKEN` when the app starts |

## ImageGallery

Images to swipe through, from files or from the network:

```typescript,no-test
import { ImageGallery, imageGalleryAddImage } from "perry/ui";

const gallery = ImageGallery((index) => console.log("image:", index));
imageGalleryAddImage(gallery, "/photos/01.jpg", "A lake at dawn");
imageGalleryAddImage(gallery, "https://cdn.example/02.jpg", "The same lake at noon");
```

- Android and Linux show only files.
- On Android the callback does not run for a swipe, only for `imageGallerySetIndex`.
- On Windows the user cannot swipe. Add buttons that call `imageGallerySetIndex`.

## RichTextEditor

Text with bold, italic and underlined parts:

```typescript,no-test
import { RichTextEditor, richTextSetHtml, richTextGetHtml, richTextToggleBold } from "perry/ui";

const editor = RichTextEditor(600, 400, (text) => console.log(text));
richTextSetHtml(editor, "<p>Hello <b>world</b></p>");
richTextToggleBold(editor);   // the selected text
```

- On Windows and Linux the HTML has only the text and its lines, not the styles.
- On Apple systems, HTML can load images and styles from the network. Pass only HTML that you trust.

## PdfView

```typescript,no-test
import { PdfView, pdfViewLoadFile, pdfViewGetPageCount, pdfViewGoToPage } from "perry/ui";

const pdf = PdfView(800, 600);
if (pdfViewLoadFile(pdf, "/tmp/report.pdf")) {
  console.log(pdfViewGetPageCount(pdf), "pages");
  pdfViewGoToPage(pdf, 2);
}
```

`pdfViewLoadFile` returns 0 if it cannot read the file. `pdfViewSetScale` zooms.

## Command palette

A window with a search field that lists commands, as many editors have:

```typescript,no-test
import { commandPaletteRegister, commandPaletteShow } from "perry/ui";

commandPaletteRegister("save", "Save", "⌘S", () => save());
commandPaletteRegister("export", "Export PDF", "", () => exportPdf());
commandPaletteShow();
```

Call `commandPaletteShow` from a [keyboard shortcut](state.md#shortcuts). Return runs a command and
Escape closes the window.

## A widget as a tooltip

`widgetSetRichTooltip(widget, content, delayMs)` shows a widget as the tooltip of another. macOS,
Windows and Linux show it when the pointer rests, iOS, visionOS and Android on a long press. tvOS and
watchOS do nothing, and on the web the program does not build. For a plain text use `widgetSetTooltip`.
