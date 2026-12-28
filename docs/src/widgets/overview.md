# Home-screen widgets

A widget shows a little information of your app outside of it: on the home screen of an iPhone or Android phone, or
on a watch. You describe it in TypeScript, and Perry writes the Swift or Kotlin source for it. You then build that
source with Xcode or Gradle, see [Platforms](platforms.md).

```typescript
{{#include ../../examples/widgets/snippets.ts:weather-widget}}
```

```bash
perry compile widget.ts --target ios-widget --app-bundle-id com.example.app -o widget_out
```

A widget is not a small app. `render` becomes native source text, so it can only use the
[components](components.md), the fields of its data, `? :` and template texts. On a computer target such as
`macos` or `linux`, `Widget({...})` compiles but does nothing. A longer example is
[`examples/widget_demo.ts`](https://github.com/PerryTS/perry/blob/main/examples/widget_demo.ts).

## The fields of `Widget` {#options}

| Field | Meaning |
|---|---|
| `kind` | A name that no other widget of the app has. |
| `displayName`, `description` | What the user sees when choosing a widget. |
| `supportedFamilies` | The [sizes](#sizes). |
| `entryFields` | The data that it shows, with types. |
| `render(entry, family)` | Builds the content. |
| `provider(config)` | Loads the data, see [Loading data](data-fetching.md). |
| `placeholder` | Data to show until the first load is done. |
| `config` | What the user can set, see below. |
| `appGroup` | For data from the app, see [Data from your app](data-fetching.md#shared). |

A file may have several `Widget({...})`.

### Types of the data

```text
entryFields: {
  title: "string",
  count: "number",
  isActive: "boolean",
  subtitle: "string?",                              // may be missing
  items: [{ name: "string", value: "number" }],     // a list
  stats: { wins: "number", losses: "number" },
}
```

## Sizes {#sizes}

| `family` | Where |
|---|---|
| `systemSmall`, `systemMedium`, `systemLarge` | iPhone, iPad and Android |
| `accessoryCircular`, `accessoryRectangular`, `accessoryInline` | Apple Watch: a circle, two or three lines, one line |

`render` gets the size as its second argument:

```typescript
{{#include ../../examples/widgets/snippets.ts:watchos-complication}}
```

## Settings for the user {#config}

```typescript
{{#include ../../examples/widgets/snippets.ts:top-sites-widget}}
```

| `type` | What the user sees |
|---|---|
| `"enum"` with `values` | A list to choose from |
| `"bool"` | A switch |
| `"string"` | A text field |

Each has a `default` and a `title`. The chosen values are the argument of `provider`, which runs again when they
change. On Apple systems this is "Edit Widget" (iOS 17 and watchOS 10 or later); on Android a page opens when
the user adds the widget.
