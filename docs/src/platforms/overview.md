# Platforms

Perry builds the same source for the platforms below. This page says what each one can do and what
it needs; the page of each platform has the details.

```bash
perry compile app.ts -o app                          # this computer
perry compile app.ts -o app --target ios-simulator
perry compile app.ts -o dist --target web            # a directory with the page
```

## Which platform can do what

| Platform | `--target` | Programs without a window | `perry/ui` uses | Limits |
|---|---|---|---|---|
| [macOS](macos.md) | *(none)*, `macos` | yes | AppKit | |
| [Windows](windows.md) | `windows` | yes | Win32 | Windows 10 and later |
| [Linux](linux.md) | `linux` | yes | GTK4 | Windows need glibc; the [musl build](../cli/flags.md#targets) has none |
| [iPhone, iPad](ios.md) | `ios` | no | UIKit | No pointer events (`onHover`) |
| [Apple TV](tvos.md) | `tvos` | no | UIKit | One window, no clipboard, no camera |
| [Apple Vision Pro](visionos.md) | `visionos` | no | UIKit | Flat windows only: no volumes or immersive spaces |
| [Apple Watch](watchos.md) | `watchos` | no | SwiftUI | A part of the widgets; the page lists them |
| [Android](android.md) | `android` | no | Android views | No pointer or right-click events |
| [Wear OS](wearos.md) | `wearos` | no | Android views | As Android; ARM64 only |
| [HarmonyOS NEXT](harmonyos.md) | `harmonyos` | no | ArkUI | A part of the widgets, for simple screens |
| [Web page](web.md) | `web` | in the page | HTML elements | [Some widgets are missing](../ui/more-widgets.md), and the program then does not build. Needs Chrome or Edge 137, Firefox 153 or Safari 27 |
| [WASI](wasi.md) | `wasi` | yes | nothing | No user interface |

The names for simulators, processors and home-screen widgets are in
[Targets](../cli/flags.md#targets).

Almost all style functions work everywhere. The
[styling support matrix](../ui/styling-matrix.md) is made from Perry's source and shows each one for
each platform. A style that a platform lacks does nothing.

## What you need to build

| For | You need |
|---|---|
| Your own system | The linker from [Installation](../getting-started/installation.md) |
| iOS, tvOS, visionOS, watchOS | A Mac with Xcode |
| Android, Wear OS | The Android SDK and NDK, a JDK and Gradle |
| HarmonyOS | DevEco Studio with the OpenHarmony SDK |
| WASI 0.2 | The WASI SDK |

For iOS, Android and WASI, Perry downloads its own library the first time, see
[Installation](../getting-started/installation.md#parts-that-perry-downloads-later). **For tvOS, visionOS, watchOS and
HarmonyOS it does not publish one**: you build it from Perry's source, and the page of the platform says how. Without these
tools, `perry run ios --remote` and `perry publish` build on Perry's server.

## Code for one platform {#platform-detection}

`__platform__` is a constant that the compiler knows. Branches for other platforms are left out of
the program:

```typescript
{{#include ../../examples/platforms/platform_detect.ts:overview-detect}}
```
