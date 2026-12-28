# Drawing and animation

`Canvas` is an area that your program paints itself, for charts, games or effects. This page also shows how to
move and fade widgets, and how to run code for each frame. watchOS shows no canvas.

## Creating a Canvas

```typescript
{{#include ../../examples/ui/canvas/snippets.ts:create}}
```

`Canvas(width, height)` creates a canvas widget; subsequent draw operations
are method calls on the returned handle.

## Drawing Shapes

### Rectangles

```typescript
{{#include ../../examples/ui/canvas/snippets.ts:rectangles}}
```

### Lines

```typescript
{{#include ../../examples/ui/canvas/snippets.ts:lines}}
```

### Circles and Arcs

```typescript
{{#include ../../examples/ui/canvas/snippets.ts:arcs}}
```

### Gradients

```typescript
{{#include ../../examples/ui/canvas/snippets.ts:gradient}}
```

`fillGradient` fills the area between the current path and the bottom edge
with a linear gradient between two RGBA colors that spans the canvas;
`direction` `0` runs top to bottom and `1` left to right. The path is
closed straight down to the bottom edge, so the example above shades the area
under its line on every backend; a path with fewer than two points fills
nothing. Only `moveTo`/`lineTo` and `arc` points (an arc as short segments) shape
the area, joined in order into one
outline: a later `moveTo` continues it rather than starting a separate area,
so draw one series per `beginPath`. The fill color set by `setFillColor` is
unchanged afterwards.

### Text

```typescript
{{#include ../../examples/ui/canvas/snippets.ts:text}}
```

## How drawing behaves

The functions follow the canvas of HTML: colours start black, the line is 1 wide, `arc` takes radians and runs
clockwise. Colours are four numbers from `0` to `1`. Some details differ:

- **Windows** draws without transparency.
- `setFont` reads texts such as `"bold 14px Arial"`, with `px` or `pt`; it ignores anything else. Linux uses only the
  first font of a list.
- The `y` of a text is its baseline.
- `drawImage` without a size uses one unit for each pixel of the image.

## Animate a widget {#animation}

```typescript
{{#include ../../examples/ui/animation/snippets.ts:opacity}}
```

```typescript
{{#include ../../examples/ui/animation/snippets.ts:position}}
```

If the first argument reads a state, setting the state runs the animation again:

```typescript
{{#include ../../examples/ui/animation/fade_in.ts}}
```

## Run code for each frame {#on-frame}

`onFrame` calls your function once, at the next frame. Call it again inside the function to go on:

```typescript,no-test
import { onFrame, cancelFrame } from "perry/ui";

function loop(timestampMs: number, deltaMs: number) {
  // move and draw
  id = onFrame(loop);
}

let id = onFrame(loop);
// later: cancelFrame(id);
```

`timestampMs` counts from the start of the app. `deltaMs` is the time since the last call of the same function, and `0`
at first.

Only macOS and the web follow the refresh of the screen; elsewhere the frames come from a timer. A browser stops
the frames of a hidden tab. macOS does not stop them when the window is hidden.
