# Apple Vision Pro

Perry builds apps with flat windows for visionOS. Volumes, immersive spaces and RealityKit are not supported.
[iOS](ios.md) explains most of what you need; this page has the differences.

You need a Mac with Xcode, not only its command line tools.

## Libraries

Perry does not publish its libraries for this system. Build them once in a copy of Perry's source, of the same version,
and tell Perry where they are:

```bash
rustup target add aarch64-apple-visionos-sim
cargo build --release -p perry-runtime-static -p perry-stdlib-static -p perry-ui-visionos --target aarch64-apple-visionos-sim
export PERRY_RUNTIME_DIR="$PWD/target/aarch64-apple-visionos-sim/release"
```

For a real device the target is `aarch64-apple-visionos`.

## Build and run

```bash
perry run visionos                                         # the open simulator
perry run visionos --device <UDID>
perry compile app.ts -o app --target visionos-simulator    # only build
```

`perry setup visionos` saves the signing keys and `perry publish visionos` uploads the app. The settings are in
[`[visionos]`](../cli/perry-toml.md#apple) of `perry.toml`:

```toml
[visionos]
bundle_id = "com.example.myvisionapp"
deployment_target = "1.0"
```

## What is different from iOS

- A `Toggle` shows only its text and cannot be switched.
- The [test server](../testing/geisterhand.md) does not work.

```typescript
{{#include ../../examples/platforms/platform_detect.ts:visionos-detect}}
```
