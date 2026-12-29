# Apple TV

Perry builds tvOS apps that people use with the remote or a game controller. They run on tvOS 17 and later.
[iOS](ios.md) explains most of what you need; this page has the differences.

You need a Mac with Xcode, not only its command line tools.

## Libraries

Perry does not publish its libraries for this system. Build them once in a copy of Perry's source, of the same version,
and tell Perry where they are:

```bash
rustup target add aarch64-apple-tvos-sim
cargo build --release -p perry-runtime-static -p perry-stdlib-static -p perry-ui-tvos --target aarch64-apple-tvos-sim
export PERRY_RUNTIME_DIR="$PWD/target/aarch64-apple-tvos-sim/release"
```

For a real Apple TV the target is `aarch64-apple-tvos`.

## Build and run

```bash
perry run tvos                                       # the open simulator
perry compile app.ts -o app --target tvos-simulator
perry compile app.ts -o app --target tvos            # for a real Apple TV
```

```typescript
{{#include ../../examples/platforms/ui/tvos_app.ts:tvos-app}}
```

`perry run` starts an app only in the simulator. The settings are in [`[tvos]`](../cli/perry-toml.md#apple) of
`perry.toml`.

## What is different from iOS

- There is no touch: the remote moves the focus from one button or field to the next, and a press chooses it.
- The app always fills the screen, 1920 × 1080 or 3840 × 2160.
- No clipboard, file dialogs, camera, `WebView`, dates, `TreeView`, `ImageGallery` or `RichTextEditor`.
- A `RadioGroup` never calls `onChange`, and a `Combobox` has no suggestions.

```typescript
{{#include ../../examples/platforms/platform_detect.ts:tvos-detect}}
```

## Games {#game-engine-support}

A native library can draw the whole screen instead of `perry/ui`, as [Bloom](https://bloomengine.dev) does. Compile with
`--features ios-game-loop`: the system gets the main thread, and your code its own.

The remote looks like a game controller:

| Remote | Controller |
|---|---|
| Swipe | Left stick (axes 0 and 1) |
| Press | Button 0 |
| Menu | Button 1 |
| Play/Pause | Button 9 |
| Arrows | Buttons 12 to 15 |
