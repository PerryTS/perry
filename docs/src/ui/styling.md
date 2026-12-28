# Styling

Give a widget colours, fonts, borders and space with a `style` object, the last argument of every widget:

```typescript
{{#include ../../examples/ui/styling/button_inline_style.ts:button-inline-full}}
```

### What `style` accepts

| Option | Type | Function that does the same later |
|---|---|---|
| `backgroundColor` | string \| PerryColor | `widgetSetBackgroundColor` |
| `color` | string \| PerryColor | `textSetColor` / `buttonSetTextColor` |
| `borderColor` | string \| PerryColor | `widgetSetBorderColor` |
| `borderWidth` | number | `widgetSetBorderWidth` |
| `borderRadius` | number | `setCornerRadius` |
| `padding` | number \| `{ top, right, bottom, left }` | `setPadding` |
| `opacity` | number (0..=1) | `widgetSetOpacity` |
| `shadow` | `{ color, blur, offsetX, offsetY }` | `widgetSetShadow` |
| `textDecoration` | `"none" \| "underline" \| "strikethrough"` | `textSetDecoration` |
| `gradient` | `{ angle, stops: [c1, c2] }`; `angle` as in CSS (see [Background Gradient](#background-gradient)) | `widgetSetBackgroundGradient` |
| `fontSize`, `fontWeight`, `fontFamily` | number / string | `textSetFont*` |
| `tooltip` | string | `widgetSetTooltip` |
| `hidden` | boolean | `widgetSetHidden` |
| `enabled` | boolean | `widgetSetEnabled` |

### Color values

Color props accept four interchangeable shapes:

```typescript,no-test
backgroundColor: "#3B82F6"                                   // hex 6/8
backgroundColor: "#3B82F6FF"                                 // hex with alpha
backgroundColor: "blue"                                      // named color
backgroundColor: { r: 0.231, g: 0.510, b: 0.965, a: 1.0 }   // PerryColor object
backgroundColor: themeColor                                  // runtime variable
```

Named colors: `white`, `black`, `red`, `green`, `blue`, `yellow`,
`cyan`, `magenta`, `gray` / `grey`, `transparent`. Hex forms supported:
`#RGB`, `#RGBA`, `#RRGGBB`, `#RRGGBBAA`.

### Padding shapes

A single number applies to all four sides; an object picks per-side:

```typescript,no-test
padding: 12                                       // all four sides 12
padding: { top: 8, right: 16, bottom: 8, left: 16 }  // per-side
```

Missing sides default to 0.

### Container styling

`VStack` and `HStack` accept `style` after the children array:

```typescript
{{#include ../../examples/ui/styling/stack_inline_style.ts:stack-inline-full}}
```

Both shapes work — `VStack(children, style?)` and `VStack(spacing, children, style?)`.

## Coming from CSS

| CSS | Perry |
|-----|-------|
| `display: flex; flex-direction: column` | `VStack(spacing, [...])` |
| `display: flex; flex-direction: row` | `HStack(spacing, [...])` |
| `width: 100%` | `widgetMatchParentWidth(widget)` |
| `padding: 10px 20px` | `padding: { top: 10, right: 20, bottom: 10, left: 20 }` |
| `gap: 16px` | `VStack(16, [...])` — first argument is the gap |
| CSS variables / design tokens | [Themes](#themes) |
| `opacity: 0.5` | `opacity: 0.5` |
| `border-radius: 8px` | `borderRadius: 8` |
| `background: #3B82F6` | `backgroundColor: "#3B82F6"` |
| `box-shadow: 0 4px 12px rgba(0,0,0,0.25)` | `shadow: { color: "#0004", blur: 12, offsetY: 4 }` |
| `text-decoration: underline` | `textDecoration: "underline"` |

## Change a style later {#imperative-api-underlying}

`widgetSet…`, `textSet…` and `buttonSet…` change a widget that exists already. They take the widget first, and a
colour as four numbers from 0 to 1: red, green, blue and opacity. Divide each part of a hex colour by 255.

```typescript
{{#include ../../examples/ui/styling/snippets.ts:imports}}
```

### Colors

```typescript
{{#include ../../examples/ui/styling/snippets.ts:colors}}
```

### Fonts

```typescript
{{#include ../../examples/ui/styling/snippets.ts:fonts}}
```

Use `"monospaced"` for the system monospaced font.

### Corner Radius

```typescript
{{#include ../../examples/ui/styling/snippets.ts:corner-radius}}
```

### Borders

```typescript
{{#include ../../examples/ui/styling/snippets.ts:borders}}
```

### Padding

```typescript
{{#include ../../examples/ui/styling/snippets.ts:padding}}
```

Use `setPadding(widget, value)` for uniform padding, or
`setPadding(widget, top, left, bottom, right)` for individual sides.
`widgetSetEdgeInsets` is an older name of it.

On macOS, padding applies to stacks, buttons (including borderless buttons),
`Text` and `AttributedText` labels, text fields, text areas, and scroll views.
Button and label padding adds to their natural size and moves the content
inside the existing background or border. Setting padding again replaces the
previous insets; setting it to zero restores the natural size.

For other macOS controls, place the control inside a padded `VStack` or `HStack`.
Development builds print a diagnostic when a native view has no padding support.

### Sizing

```typescript
{{#include ../../examples/ui/styling/snippets.ts:sizing}}
```

### Opacity

```typescript
{{#include ../../examples/ui/styling/snippets.ts:opacity}}
```

### Background Gradient

```typescript
{{#include ../../examples/ui/styling/snippets.ts:gradient}}
```

The `gradient` style option takes the angle of CSS `linear-gradient(<angle>deg, c1, c2)`:
`0` runs bottom to top, `90` left to right, `180` top to bottom and `270` right to left.
Any finite angle is valid, negative ones and ones past `360` included; a non-finite angle
runs top to bottom, as CSS does without one.

`--target web` draws the exact angle. Every other target draws the nearest of the four
directions above, and a diagonal (`45`, `135`, `225`, `315`) takes the next direction
clockwise (`45` → `90`, `135` → `180`, `225` → `270`, `315` → `0`). `--target web-legacy`
still reads the value as a `0`/`1` direction.

`widgetSetBackgroundGradient` takes a direction, not an angle: below `0.5` the gradient
runs top to bottom, otherwise left to right.

### Control Size

```typescript
{{#include ../../examples/ui/styling/snippets.ts:control-size}}
```

| Value | Size |
|---|---|
| `0` | mini |
| `1` | small |
| `2` | regular |
| `3` | large |

The numbers mean the same on every platform, and any other integer is regular. macOS
uses the native control sizes, Android scales the view, and Linux, Windows and the web
change the font size. On iOS, tvOS, visionOS, watchOS and the Fluent controls of
`--target windows-winui` it has no effect.

### Tooltips

```typescript
{{#include ../../examples/ui/styling/snippets.ts:tooltip}}
```

> **macOS/Windows/Linux**: Native tooltips. **iOS/Android**: No tooltip support. **Web**: HTML `title` attribute.

### Enabled/Disabled

```typescript
{{#include ../../examples/ui/styling/snippets.ts:enabled}}
```

### Example

```typescript
{{#include ../../examples/ui/styling/counter_card.ts}}
```

### Use a style more than once

Write a function:

```typescript
{{#include ../../examples/ui/styling/snippets.ts:card-helper}}
```

For a larger app, see [Themes](#themes).

## Platform support

Every property works on every platform unless this page says otherwise. The
[styling matrix](styling-matrix.md) has the details.

## Appearance-adaptive colors (macOS)

Custom colors can supply light and dark variants on the native macOS backend.
Each setter takes the widget, four light RGBA components, then four dark RGBA
components (all in `[0, 1]`):

```typescript
{{#include ../../examples/ui/styling/appearance_colors.ts}}
```

`widgetSetDynamicBorderColor` and `buttonSetDynamicContentTintColor` accept the
same arguments for borders and button icons. Border width is still set separately
with `widgetSetBorderWidth`. `textSetDynamicColor` also supports button titles,
like `textSetColor`.

The colours change with the appearance of the window. Calling the ordinary colour
function replaces them. They work on macOS only.

## Themes {#themes}

`perry-styling` keeps the colours and sizes of an app in one JSON file, with a light and a dark version. **It is not on
npm**: copy [`packages/perry-styling`](https://github.com/PerryTS/perry/tree/main/packages/perry-styling) from Perry's
repository into your project.

```json
{
  "colors": { "primary": "#007AFF", "primary-dark": "#0A84FF", "text": "#000000", "text-dark": "#FFFFFF" },
  "spacing": { "sm": 4, "md": 8 },
  "radius": { "md": 8 },
  "fontSize": { "body": 14, "heading": 20 },
  "borderWidth": { "thin": 1 }
}
```

A name with `-dark` is the version for dark mode. Make the TypeScript file from it:

```bash
perry-styling generate --tokens tokens.json --out src/theme.ts
```

```typescript,no-test
import { getTheme, applyTextColor, applyFontSize } from "perry-styling";
import { theme } from "./theme";

const t = getTheme(theme);   // light or dark, as the system is now
const c = t.colors.text;

applyTextColor(label, c.r, c.g, c.b, c.a);
applyFontSize(label, t.fontSize.heading);
```

There is an `apply…` function for the background, radius, border, padding, opacity, gradient, font, width and
tooltip of a widget, and for the colours of a button. They take the parts of a colour one by one, not the colour
object. `isMac`, `isIOS`, `isAndroid`, `isWindows`, `isLinux`, `isDesktop` and `isMobile` say where the program runs.
