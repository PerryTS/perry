# Components

What a [widget](overview.md) can contain. These come from `perry/widget`; they are not the widgets of `perry/ui`.

```typescript
{{#include ../../examples/widgets/snippets.ts:stats-widget}}
```

| Component | What it shows |
|---|---|
| `Text(text, style?)` | A text. Template texts such as `` `${entry.count} items` `` work. |
| `VStack([...], style?)`, `HStack([...])`, `ZStack([...])` | Things below, beside or on top of each other. |
| `Spacer()`, `Divider()` | Free space, a line. |
| `Image("star.fill")` | An SF Symbol on Apple systems, a drawable on Android. |
| `Label("Downloads", "arrow.down.circle")` | A symbol with a text. |
| `ForEach(entry.items, (item) => ...)` | One component for each entry of a list. |
| `Gauge(value, …)` | A ring or bar. **Only on watches**; Android phones show a text instead. |

Use `? :` to choose:

```typescript
{{#include ../../examples/widgets/snippets.ts:conditional-render}}
```

## Style {#style}

The style is an object at the end of the call. Chained calls such as `Text("hi").font("title")` stop the build.

| Field | Example |
|---|---|
| `font` | `"title"`, `"headline"`, `"body"`, `"caption"` |
| `fontWeight` | `"bold"` |
| `color` | `"red"` or `"#FF6600"` |
| `padding` | `16`, the same on all sides |
| `frame` | `{ width: 120, height: 40 }` |
| `maxWidth` | `"infinity"` to use the whole width |
| `minimumScaleFactor` | `0.5` lets a text shrink; not on Android |
| `containerBackground` | `"blue"`, the colour behind the widget |
| `url` | `"myapp://detail/123"`, opened by a tap; not on Wear OS |
