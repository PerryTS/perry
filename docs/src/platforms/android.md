# Android

Perry compiles TypeScript apps for Android using JNI (Java Native Interface).

## Requirements

- Android NDK
- Android SDK
- Rust Android targets:
  ```bash
  rustup target add aarch64-linux-android armv7-linux-androideabi
  ```

## Building

```bash
perry app.ts -o app --target android
```

Local Android and Wear OS runs extract the Gradle project and Kotlin/Java bridge
from the Perry executable. Release installs do not need a Perry source checkout
or `PERRY_WORKSPACE_ROOT` to obtain this template. The local build still requires
the Android SDK, Gradle, and Java toolchain.

Android needs a Gradle project because an APK holds a Kotlin activity that starts the
native library, resources and dependencies such as Google Maps, and Gradle is the tool
that compiles, packs and signs them. An iOS app is a folder with the executable, an
`Info.plist` and its resources, so Perry writes the `.app` itself and needs no Xcode project.

## Threading

The compiled program's `main()` runs on the Activity's UI thread, and so does
every later entry into JavaScript: widget callbacks, timers and promise jobs
(the 8 ms pump), deep links and notification taps. This is the same model as
iOS and macOS. Keep top-level work short — a long-running `main()` delays the
first frame and, past about five seconds, triggers an ANR. Move heavy work into
`perry/thread` workers or split it across `setTimeout` ticks.

## UI Toolkit

Perry maps UI widgets to Android views via JNI:

| Perry Widget | Android Class |
|-------------|--------------|
| Text | TextView |
| Button | Button |
| TextField | EditText |
| SecureField | EditText (ES_PASSWORD) |
| Toggle | Switch |
| Slider | SeekBar |
| Picker | Spinner + ArrayAdapter |
| Image | ImageView |
| VStack | LinearLayout (vertical) |
| HStack | LinearLayout (horizontal) |
| ZStack | FrameLayout |
| ScrollView | ScrollView |
| Canvas | Canvas + Bitmap |
| NavigationStack | FrameLayout |

## Android-Specific APIs

- **Dark mode**: `Configuration.uiMode` detection
- **Preferences**: SharedPreferences
- **Keychain**: SharedPreferences private to the app (not encrypted)
- **Notifications**: NotificationManager
- **Open URL**: `Intent.ACTION_VIEW`
- **Alerts**: `PerryBridge.showAlert`
- **Sheets**: Dialog (modal)

## Splash Screen

Perry's Android template includes a splash theme (`Theme.Perry.Splash`) that displays a `windowBackground` drawable during cold start. Configure it via `perry.splash` in `package.json`:

```json
{
  "perry": {
    "splash": {
      "image": "logo/icon-256.png",
      "background": "#FFF5EE"
    }
  }
}
```

The image is centered via a `layer-list` drawable with a solid background color. The activity switches to the normal theme in `onCreate` before inflating the layout, so the splash disappears as soon as the app is ready.

For full control, provide custom drawable and theme XML files:

```json
{
  "perry": {
    "splash": {
      "android": {
        "layout": "splash/splash_background.xml",
        "theme": "splash/themes.xml"
      }
    }
  }
}
```

See [Project Configuration](../cli/package-json.md#splash) for the full config reference.

## Device Check from Native Libraries

A native library linked into the app can refuse a device before any app code runs. An example
is a GPU engine on a phone without the graphics it needs. The library exports:

```c
const char *perry_device_unsupported_reason(const char *files_dir, const char *build);
```

- **NULL:** the app starts.
- **Anything else:** the reason, as text for the user. The pointer must stay valid for the life
  of the process. Instead of the app, `PerryActivity` shows the title "`<App>` can't run on
  this device", the reason, and a Close button.

`files_dir` is the Activity's files directory and `build` the app's version code, for a library
that keeps state across starts. Without the symbol, the app starts. The check runs once for each
`PerryActivity`, so possibly more than once in a process, after `libperry_app.so` is loaded and
before `nativeInit`. At most one library in an app can define the symbol.

## Manifest Features from Native Libraries

A package with a `perry.nativeLibrary` block can ask for `<uses-feature>` lines in the app's
`AndroidManifest.xml`, under `targets.android.uses_features`. For example, a GPU engine that
needs Vulkan 1.1 declares:

```json
"perry": {
  "nativeLibrary": {
    "targets": {
      "android": {
        "uses_features": [
          { "name": "android.hardware.vulkan.version", "version": "0x00401000", "required": true },
          { "name": "android.hardware.vulkan.level", "version": "0", "required": true }
        ]
      }
    }
  }
}
```

`perry run android` adds each line before `<application>`. The store then does not offer the
app to devices without the feature.

- `version` is optional, and `required` defaults to `true`.
- A name the manifest already declares is left alone, so the app's own line wins.
- An entry whose name is not letters, digits, `.` and `_`, or whose version is not decimal digits
  or `0x` hex, is skipped with a warning.

## Differences from Desktop

- **Touch-only**: No hover events, no right-click context menus
- **Single window**: Multi-window maps to Dialog views
- **Toolbar**: A row of buttons above the content
- **Font**: Typeface-based font family support

## Next Steps

- [Wear OS](wearos.md) — full watch apps on the same Android backend
- [Platform Overview](overview.md) — All platforms
- [UI Overview](../ui/overview.md) — UI system
