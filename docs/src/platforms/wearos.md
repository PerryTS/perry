# Wear OS

A Wear OS app is an [Android](android.md) app on a watch. Perry builds the same program and packs it for the watch. This page
has only the differences. For the small screens beside the watch face, see [Tiles](../widgets/platforms.md#wear-os).

```typescript
{{#include ../../examples/platforms/ui/wearos_app.ts:wearos-app}}
```

```bash
perry run wearos                              # a connected watch or an emulator
perry compile app.ts -o app --target wearos   # only the library with your program
```

`perry run wearos` marks the app as a watch app that needs no phone. It runs on Wear OS 3 and later, on ARM64 watches only.

## Make an emulator

You need what [Android](android.md) needs, and an image of Wear OS for ARM64:

```bash
sdkmanager "emulator" "system-images;android-34;android-wear;arm64-v8a"
avdmanager create avd -n perry_wear \
  -k "system-images;android-34;android-wear;arm64-v8a" -d wearos_large_round
emulator -avd perry_wear
```

## Good to know

- The screen is small and round. Use a `ScrollView`, short texts, and room at the edges.
- `__platform__` is `2`, as on a phone: at run time the watch is an Android device.
- `perry.toml` has no section for Wear OS; it uses [`[android]`](../cli/perry-toml.md#android).
- `perry publish` treats the app as an Android app.
