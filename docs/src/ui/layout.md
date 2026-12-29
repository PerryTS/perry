# Layout

Containers place widgets in columns, rows and layers. You put them inside each other until the window looks right:

```typescript
{{#include ../../examples/ui/layout/nesting.ts}}
```

## VStack and HStack {#stacks}

`VStack(spacing, children)` is a column and `HStack(spacing, children)` a row. The spacing is the gap between two
children, in points.

```typescript
{{#include ../../examples/ui/layout/snippets.ts:vstack}}
```

```typescript
{{#include ../../examples/ui/layout/snippets.ts:hstack}}
```

### Spacer and Divider {#spacer}

`Spacer()` takes all the free room and pushes the other widgets apart. `Divider()` is a line.

```typescript
{{#include ../../examples/ui/layout/snippets.ts:pattern-toolbar}}
```

### Alignment

`stackSetAlignment(stack, value)` places the children across the stack:

```typescript
{{#include ../../examples/ui/layout/snippets.ts:alignment}}
```

| `VStack` | | `HStack` | |
|---|---|---|---|
| `5` | left | `3` | top |
| `9` | centre | `12` | centre |
| `7` | as wide as the stack | `4` | bottom |

### Distribution

`stackSetDistribution(stack, value)` shares the room along the stack:

```typescript
{{#include ../../examples/ui/layout/snippets.ts:distribution}}
```

| Value | Result |
|---|---|
| `0` | One child grows to fill the room (default) |
| `1` | All children have the same size |
| `2` | Children grow in proportion to their content |
| `3` | Equal gaps |
| `4` | Equal distance between the centres |

### Stacks with built-in padding

`VStackWithInsets` and `HStackWithInsets` take the spacing and then the padding: top, left, bottom, right. Add the
children with `widgetAddChild`.

```typescript
{{#include ../../examples/ui/layout/snippets.ts:insets-stack}}
```

## Size

A widget is as large as its content. To change that:

| Function | What it does |
|---|---|
| `widgetSetWidth(w, n)`, `widgetSetHeight(w, n)` | Fix the size |
| `widgetMatchParentWidth(w)`, `widgetMatchParentHeight(w)` | Fill the container |
| `widgetSetMaxWidth(w, n)` | Fill the width up to a limit and stay in the middle. **macOS and web only** |
| `widgetSetHugging(w, n)` | Which child of a stack grows: a low number such as `1` grows, a high one such as `750` keeps its size |

A text field that takes the rest of a row:

```typescript
{{#include ../../examples/ui/layout/snippets.ts:pattern-search-row}}
```

A column that is easy to read in a wide window. The limit includes the padding:

```typescript
{{#include ../../examples/ui/layout/max-width.ts}}
```

## ScrollView

Shows a part of a content that is too long, and scrolls down:

```typescript
{{#include ../../examples/ui/layout/snippets.ts:scrollview}}
```

`scrollviewScrollTo(scroll, x, y)` moves to `y`, and `scrollviewGetOffset(scroll)` says where it is. `x` works on iOS only.

## LazyVStack

A list for thousands of rows. It asks your function for a row only when the row can be seen:

```typescript
{{#include ../../examples/ui/layout/snippets.ts:lazyvstack}}
```

- `lazyvstackUpdate(list, count)` draws the list again after your data changed.
- `lazyvstackSetRowHeight(list, points)` sets the height of all rows; the default is 44. Linux and Windows ignore it.
- Make new widgets in the function each time. Perry throws a row away when it leaves the screen
  (see [Binding lifetime](state.md#binding-lifetime)); the web keeps it until the list changes.
- On Linux and Windows all rows are made at once. watchOS has no `LazyVStack`.

## Load more, pull to refresh {#scroll-events}

| Function | Runs your function when | Works on |
|---|---|---|
| `scrollviewSetScrollEndCallback(scroll, cb, points)` | The user is this near to the end | All but watchOS and web |
| `lazyvstackSetScrollEndCallback(list, cb, rows)` | This many rows are left | macOS, iOS, tvOS, visionOS, Android, web |
| `scrollviewSetRefreshControl(scroll, cb)` | The user pulls the content down | iOS and visionOS |
| `lazyvstackSetRefreshControl(list, cb)` | The same for a list | iOS and visionOS |

Call `scrollviewEndRefreshing` or `lazyvstackEndRefreshing` when the new data is there.

## NavStack

Screens on top of each other, with a way back. `navstackPush(stack, view, title)` opens one and
`navstackPop(stack)` closes it:

```typescript
{{#include ../../examples/ui/layout/snippets.ts:navstack}}
```

## ZStack

Layers, the first child at the back:

```typescript
{{#include ../../examples/ui/layout/snippets.ts:zstack}}
```

## Overlays

A child at a fixed place, such as a badge on an icon. It works on **macOS, Linux and the web**; on Linux the
container must be a `ZStack`. Windows puts the widget in the container as an ordinary child, and the other systems
do not show it.

```typescript
{{#include ../../examples/ui/layout/snippets.ts:pattern-floating-badge}}
```

## SplitView

Panes side by side, for example a sidebar and its content:

```typescript
{{#include ../../examples/ui/layout/snippets.ts:split-view}}
```

On macOS and Linux the user can move the line between them; Linux takes two panes only. iOS, visionOS, tvOS, Android,
watchOS and the web place the panes side by side. **On Windows nothing appears.**

`frameSplitCreate(width)` and `frameSplitAddChild` make a split view whose first pane has a fixed width. They work on iOS,
visionOS and tvOS.

## Change the children {#child-management}

```typescript
{{#include ../../examples/ui/layout/snippets.ts:child-management}}
```

| Function | What it does |
|---|---|
| `widgetAddChild(parent, child)` | Adds at the end |
| `widgetAddChildAt(parent, child, index)` | Adds at a place |
| `widgetRemoveChild(parent, child)` | Removes one |
| `widgetReorderChild(parent, from, to)` | Moves one |
| `widgetClearChildren(parent)` | Removes all |

### Detaching hidden views

A child hidden with `widgetSetHidden(w, 1)` leaves no gap: the others close up. On macOS and with
`--target windows-winui`, `stackSetDetachesHidden(stack, 0)` keeps its place free. Elsewhere the function does nothing.

## Links and routes

In a browser each view of your app can have an address, so that people can bookmark it and use the back button.
`Link(text, href)` is a link; one to the same site changes the address without loading the page again.

```typescript,no-test
import { Link, routerCurrentPath, routerOnChange, Text, textSetString, VStack } from "perry/ui";

const view = Text(routerCurrentPath());
routerOnChange((path) => textSetString(view, path));
VStack(8, [Link("Requests", "/requests"), Link("Helpers", "/helpers"), view]);
```

- `routerCurrentPath()` is the address now: path, query and fragment.
- `routerNavigate(path)` goes to another. It throws for another site.
- `routerOnChange(cb)` runs after each change, for the life of the page. Register it once.
- A `javascript:` link is only text.

Outside the browser there are no addresses: the router functions do nothing and `routerCurrentPath()` returns `""`
(on HarmonyOS, do not use its value). A `Link` there opens `http`, `https`, `mailto` and `tel` in the default app, but
does nothing on tvOS, watchOS and HarmonyOS.
