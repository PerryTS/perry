# Platforms

How to build a [widget](overview.md) for each platform. Perry writes source files; Xcode or Gradle makes the widget
from them.

| Platform | `--target` | Perry writes | Needs |
|---|---|---|---|
| iPhone, iPad | `ios-widget`, `ios-widget-simulator` | Swift | iOS 17 |
| Apple Watch | `watchos-widget`, `watchos-widget-simulator` | Swift | watchOS 9, settings from 10 |
| Android | `android-widget` | Kotlin, XML | Glance |
| Wear OS | `wearos-tile` | Kotlin | Tiles, Horologist |

## iOS and watchOS {#apple}

```bash
perry compile widget.ts --target ios-widget --app-bundle-id com.example.app -o widget_out
xcrun --sdk iphoneos swiftc -target arm64-apple-ios17.0 \
  widget_out/*.swift -framework WidgetKit -framework SwiftUI \
  -o widget_out/WidgetExtension
```

For the watch use `--target watchos-widget`, `--sdk watchos` and `arm64-apple-watchos9.0`. The system gives the
extension little memory, on a watch even less than on a phone, and loads it only now and then.

## Android {#android}

```bash
perry compile widget.ts --target android-widget --app-bundle-id com.example.app -o widget_out
```

1. Copy the `.kt` files to the package folder of your app, and `xml/` to `app/src/main/res/xml/`.
2. Merge `AndroidManifest_snippet.xml` into `AndroidManifest.xml`.
3. Add the dependency `androidx.glance:glance-appwidget:1.1.0`.

A small widget takes 2×2 cells, a medium one 4×2 and a large one 4×4.

## Wear OS {#wear-os}

The widget becomes a tile: a card that the user reaches by swiping. For a whole app on the watch, see
[Wear OS](../platforms/wearos.md).

```typescript
{{#include ../../examples/widgets/snippets.ts:wearos-tile}}
```

```bash
perry compile widget.ts --target wearos-tile --app-bundle-id com.example.app -o tile_out
```

Copy the `.kt` files into the Wear OS module, merge `AndroidManifest_snippet.xml`, and add:

```groovy
dependencies {
    implementation "com.google.android.horologist:horologist-tiles:0.6.5"
    implementation "androidx.wear.tiles:tiles-material:1.4.0"
    implementation "androidx.wear.tiles:tiles:1.4.0"
}
```

A linear `Gauge` and a `Label` appear as text there, and a tile cannot open a link.
