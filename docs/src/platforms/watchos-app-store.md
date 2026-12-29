# Watch app in the App Store

`perry publish watchos` builds and uploads a watch app on Perry's server. This page is for people who build and upload
it themselves. Read [Apple Watch](watchos.md) first.

## 1. Build for both processors

The App Store wants `arm64` in every watch app, and also `arm64_32` in one that runs on a watchOS older than 27. Build both,
with the same oldest version, and join them:

```bash
# Series 4 to 8 and SE
PERRY_WATCHOS_ARM64_32=1 PERRY_WATCHOS_MIN=11.0 \
PERRY_RUNTIME_DIR=target/arm64_32-apple-watchos/release \
  perry compile app.ts -o AppA32 --target watchos

# Series 9 and later
PERRY_RUNTIME_DIR=target/aarch64-apple-watchos/release \
  perry compile app.ts -o AppA64 --target watchos

xcrun vtool -set-build-version watchos 11.0 26.5 -replace -output AppA64.min AppA64.app/AppA64
lipo -create -output App.fat AppA32.app/AppA32 AppA64.min
lipo -info App.fat        # arm64_32 arm64
```

If you use `--features watchos-swift-app`, set `PERRY_ENTRY_SYMBOL=_perry_user_main` for both. Replace the program in the
watch app by `App.fat`, and set `MinimumOSVersion` in its `Info.plist` to the same version, here `11.0`.

## 2. Put it into an iPhone container

App Store Connect takes a watch app only inside an iOS app. That one is empty and never starts: a small Swift app
for `arm64-apple-ios`.

```text
Payload/
  Container.app/                 com.example.app
    <empty iOS program>
    Info.plist
    embedded.mobileprovision
    Watch/
      WatchApp.app/              com.example.app.watchkitapp
        <App.fat>
        Info.plist
        embedded.mobileprovision
```

| `Info.plist` of | Key | Value |
|---|---|---|
| Watch app | `WKApplication` | `true` |
| | `WKWatchOnly` | `true`; leave out `WKCompanionAppBundleIdentifier` |
| | `CFBundleIdentifier` | `com.example.app.watchkitapp` |
| | `MinimumOSVersion` | as above |
| | `UIDeviceFamily` | `[4]` |
| Container | `ITSWatchOnlyContainer` | `true` |
| | `LSApplicationLaunchProhibited` | `true` |
| | `CFBundleIdentifier` | `com.example.app` |
| | `UISupportedInterfaceOrientations` | all four |

## 3. Sign

Both apps need their own identifier and profile. Create a new app in App Store Connect: one that already has an iPhone app
cannot become a watch-only app.

```bash
codesign --force --sign "Apple Distribution: <Team>" \
  --entitlements watch.entitlements Container.app/Watch/WatchApp.app
codesign --force --sign "Apple Distribution: <Team>" \
  --entitlements stub.entitlements Container.app
codesign --verify --deep --strict Container.app
```

## 4. Upload

Use Transporter; `altool` does not take watch apps. Transporter checks the package first, so its messages tell you what is
wrong.

```bash
mkdir Payload && cp -R Container.app Payload/ && zip -qr App.ipa Payload
iTMSTransporter -m upload -assetFile App.ipa -apiKey <KEY_ID> -apiIssuer <ISSUER_ID>
```

## Try it on your own watch

Sign the watch app with a development profile that lists your watch and has `get-task-allow`. Switch on Developer Mode on the
watch and select it once in Xcode under *Window → Devices and Simulators*. Then:

```bash
xcrun devicectl device install app --device <UDID> WatchApp.app
```

The program must be built for the processor of that watch.
