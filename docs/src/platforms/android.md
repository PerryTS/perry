# Android

Perry builds Android apps from the same `perry/ui` program as on the desktop. They run on Android 10 and later.

You need:

- the Android SDK, with `ANDROID_HOME` set to it
- its NDK, with `ANDROID_NDK_HOME` set to it
- JDK 17 or later
- Gradle 8.10.2 or later, which Perry uses to pack the app

`perry run android --remote` builds on Perry's server instead.

```bash
perry run android                              # a connected phone or an emulator
perry compile app.ts -o app --target android   # only the library with your program
```

`perry run android` makes a Gradle project beside the output, in `android-build/`, builds it and starts the app. It
makes that directory again each time, so do not edit it. For an emulator on an Intel or AMD computer, compile with
`--target android-x86_64`.

Android needs a Gradle project because the app holds more than your program: Kotlin code, resources and Google
libraries, which Gradle compiles, packs and signs. An iOS `.app` is a folder with the program, an `Info.plist` and
resources, so Perry writes it without an Xcode project.

`perry setup android` saves the signing key and `perry publish android` uploads the app to Google Play. The settings
are in [`[android]`](../cli/perry-toml.md#android) of `perry.toml`.

## What is different from the desktop

- Your program runs on the thread that draws. After about five seconds of work without a pause Android offers to close
  the app. Give long work to a [thread](../threading/overview.md).
- No menu bar, tray, `onHover` or right click. A second window is a dialog, and a toolbar is a row of buttons.
- **The keychain is not encrypted.** It is a private file of the app.
- No `PdfView`, command palette or sharing.
- `MapView` needs a [key from Google](../ui/more-widgets.md#mapview).

The picture that shows while the app starts comes from [`splash`](../cli/package-json.md#splash).

## For native libraries

This part is for authors of a [native library](../native-libraries/authoring-guide.md).

### Ask for a hardware feature {#manifest-features-from-native-libraries}

A package can add `<uses-feature>` lines to the manifest, so that the store hides the app from devices that lack them:

```json
"perry": {
  "nativeLibrary": {
    "targets": {
      "android": {
        "uses_features": [
          { "name": "android.hardware.vulkan.version", "version": "0x00401000", "required": true }
        ]
      }
    }
  }
}
```

`version` is optional and `required` is `true` by default. A line that the app has itself wins.

### Refuse a device {#device-check-from-native-libraries}

One library of the app can stop it before any of your code runs, for example on a phone without the right graphics:

```c
const char *perry_device_unsupported_reason(const char *files_dir, const char *build);
```

Return `NULL` to start the app. Any other text appears on the screen as the reason, with a button to close. The text must
stay valid. `files_dir` is the private directory of the app and `build` its version code. The function can run more than
once.
