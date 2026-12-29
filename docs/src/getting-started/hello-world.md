# Your first program

This page takes you from one line of TypeScript to a program with a window. It assumes
that [Perry is installed](installation.md).

## Compile and run

Save this as `hello.ts`:

```typescript
{{#include ../../examples/getting-started/hello.ts}}
```

```bash
perry hello.ts -o hello
./hello
```

`hello` is a native program. You can copy it to another computer with the same system,
and it runs without Node.js or Perry.

`perry run hello.ts` compiles and runs in one step, and `perry dev hello.ts` does it again
each time you save a file.

## Ordinary TypeScript

```typescript
{{#include ../../examples/getting-started/snippets.ts:variables-functions}}
```

`async` and `await`, `fetch` and the [Node.js modules](../stdlib/node-modules.md) work as
in Node.js:

```typescript
{{#include ../../examples/getting-started/async_fetch.ts}}
```

## All processor cores

`perry/thread` runs a function on several threads:

```typescript
{{#include ../../examples/getting-started/multi_threading.ts}}
```

See [Threads](../threading/overview.md).

## A window

```typescript
{{#include ../../examples/ui/counter.ts}}
```

```bash
perry counter.ts -o counter
./counter
```

A window opens with a label and a button, both controls of your system.

- `State(0)` holds a value. A `Text` that reads `count.value` in a template string changes
  when you call `count.set(...)`.
- `VStack(16, [...])` puts widgets below each other, 16 points apart.
- `App({...})` opens the window.

The same file builds for a phone or for the web:

```bash
perry counter.ts -o counter --target ios-simulator
perry counter.ts -o counter --target android
perry run web counter.ts
```

## Colors and sizes

Functions change how a widget looks. The first argument is the widget, and colors are red,
green, blue and opacity from 0 to 1.

```typescript
{{#include ../../examples/getting-started/styled_counter.ts}}
```

## A list

```typescript
{{#include ../../examples/ui/state/todo_app.ts}}
```

`ForEach(count, render)` calls `render` with each index from 0. Keep the items in one
state and their number in another.

## Next

- [Projects](project-config.md): more than one file, npm packages, settings
- [Native UI](../ui/overview.md): all widgets
- [What works](../language/supported-features.md) and
  [what does not](../language/limitations.md)
