# Apple Watch

Perry builds apps that run on the watch alone, without an iPhone app. The widgets are drawn with SwiftUI, and only a part
of them exists there.

You need a Mac with Xcode, not only its command line tools. [Watch faces and complications](../widgets/platforms.md#apple) are a separate program.

```typescript
{{#include ../../examples/platforms/ui/counter_app.ts:counter}}
```

## Which watches

| Watch | Processor | Build with |
|---|---|---|
| Series 9 and later, Ultra 2 and later, SE 3, with watchOS 26 | `arm64` | `--target watchos` |
| Series 4 to 8, SE 1 and 2 | `arm64_32` | `--target watchos` and `PERRY_WATCHOS_ARM64_32=1` |
| Simulator | `arm64` | `--target watchos-simulator` |

The simulator cannot run an `arm64_32` program; that needs a real watch. The App Store wants
[both in one file](watchos-app-store.md).

## Libraries {#building-for-device}

Perry does not publish its libraries for the watch. Build them in a copy of Perry's source, of the same version, with
nightly Rust. Take `aarch64-apple-watchos-sim`, `aarch64-apple-watchos` or `arm64_32-apple-watchos` as the target:

```bash
rustup component add rust-src --toolchain nightly
cargo +nightly build -Z build-std=std,panic_abort --release \
  -p perry-runtime-static -p perry-ui-watchos --target aarch64-apple-watchos-sim
export PERRY_RUNTIME_DIR="$PWD/target/aarch64-apple-watchos-sim/release"
```

## Build and run

```bash
perry run watchos                                         # the open simulator
perry compile app.ts -o app --target watchos-simulator    # only build
```

`perry run` starts an app only in the simulator. The settings are in [`[watchos]`](../cli/perry-toml.md#apple) of
`perry.toml`, and `perry setup watchos` saves the signing keys.

For `arm64_32`, `PERRY_WATCHOS_MIN` sets the oldest watchOS version (default: 11.0).

## Widgets

These work: `Text`, `Button`, `Toggle`, `Slider`, `Picker`, `WheelPicker`, `ProgressView`, `ImageSymbol`, `MapView`,
`VStack`, `HStack`, `ZStack`, `ScrollView`, `Section`, `NavStack`, `Spacer`, `Divider`.

These do nothing: `TextField`, `Canvas`, `LazyVStack`, `TabBar`, `BottomNavigation`, `WebView`, `CameraView`, `Table`
and the other [special widgets](../ui/more-widgets.md). There are no file dialogs, menus or second windows.

Colours, fonts, size, padding, round corners, opacity, `widgetSetHidden` and `widgetSetEnabled` work.

```typescript
{{#include ../../examples/platforms/platform_detect.ts:watchos-detect}}
```

## Draw the screen yourself {#app-rendering-modes}

A native library can replace the SwiftUI screen, for a game for example:

| Flag | The library provides |
|---|---|
| `--features watchos-swift-app` | Its own SwiftUI `@main` app |
| `--features watchos-game-loop` | The drawing; Perry starts the app |

Your TypeScript then runs on its own thread, as the C function `__perry_user_main`. For `arm64_32`, also set
`PERRY_ENTRY_SYMBOL=_perry_user_main`, because the tool that renames the function fails there.
