# System APIs

`perry/system` gives an app the services of the system it runs on: stored settings, secrets,
notifications, the microphone, the location and more. You need it for apps with a window; a command-line
program rarely does. It works together with [`perry/ui`](../ui/overview.md).

```typescript
{{#include ../../examples/system/snippets.ts:preferences}}
```

Three subjects have their own page: [Notifications](notifications.md),
[Microphone and sound](audio.md) and [Location and photos](geolocation.md). Two neighbours are modules of
their own: [`perry/media`](media.md) and [`perry/background`](background.md).

## What works where {#support}

A desktop or mobile program can still call a function that its platform does not have: it does nothing or
gives an empty answer, and prints a warning once.

| Function | macOS | iOS | tvOS, visionOS | watchOS | Android | Windows | Linux | Web |
|---|---|---|---|---|---|---|---|---|
| Preferences, dark mode, device, locale | yes | yes | yes | yes | yes | yes | yes | yes |
| `keychainSave`, `keychainGet`, `keychainDelete` | yes | yes | yes | yes | not encrypted | yes | not encrypted | not encrypted |
| `openURL` | yes | yes | yes | no | yes | yes | yes | yes |
| `notificationSend` | yes | yes | yes | yes | yes | yes | yes | yes |
| `notificationSchedule`, `notificationCancel`, `notificationOnTap` | yes | yes | no | yes | yes | no | no | no |
| Push notifications | yes | yes | no | no | [needs Firebase](notifications.md#push) | no | no | no |
| `geolocation…`, `imagePickerPick` | yes | yes | no | no | yes | no | no | no |
| `shareText` | yes | yes | no | no | no | no | no | no |
| `shareUrl` | yes | yes | no | no | no | no | no | yes |
| `hapticPlay` | yes | yes | no | yes | yes | no | no | yes |
| `networkGetStatus`, `networkOnChange` | yes | yes | no | no | yes | no | no | no |
| `appOnOpenUrl` | yes | yes | no | no | yes | no | no | no |
| `appGroupSet`, `appGroupGet`, `appGroupDelete` | yes | yes | yes | yes | no | no | no | no |
| `getOSVersion` | yes | yes | yes | yes | no | no | no | no |
| `getSafeAreaInsets` | zeros | yes | yes | no | no | no | no | no |
| `takeScreenshot` | yes | yes | yes | no | no | yes | yes | no |

## Preferences

`preferencesSet(key, value)` takes a string or a number. `preferencesGet(key)` gives it back with the same
type, or `undefined`. The values stay when the app is closed. They are not encrypted.

| Platform | Where |
|---|---|
| Apple systems | `NSUserDefaults` |
| Android | `SharedPreferences` |
| Windows | `%APPDATA%\Perry\<program>\prefs.ini` |
| Linux | `~/.config/perry/apps/<program>/prefs.ini` |
| Web | `localStorage` |

## Secrets: the keychain {#keychain}

```typescript
{{#include ../../examples/system/snippets.ts:keychain}}
```

| Platform | Where | Encrypted |
|---|---|---|
| Apple systems | Keychain | yes |
| Windows | `%APPDATA%\Perry\<program>\keychain.dat` | yes, with DPAPI for the Windows user |
| Android | `SharedPreferences` of the app | **no** |
| Linux | `~/.local/share/perry/apps/<program>/keychain`, readable only by the user | **no** |
| Web | `localStorage` | **no** |

In a browser every script of the same origin can read these values. Keep secrets on a server there.

## Open a URL

```typescript
{{#include ../../examples/system/snippets.ts:open-url}}
```

It opens the browser, or the app that handles the address.

## Dark mode

```typescript
{{#include ../../examples/system/snippets.ts:dark-mode}}
```

## The device

```typescript
{{#include ../../examples/system/snippets.ts:device}}
```

- `getDeviceIdiom()` is `"phone"`, `"pad"`, `"mac"`, `"tv"`, `"watch"`, `"vision"` or `"desktop"`
  (Windows and Linux). An Android device is always `"phone"`. In a browser, a touch screen is `"phone"`
  below a width of 600 px and `"pad"` above it; anything else is `"desktop"`.
- `getDeviceModel()` is the model name of the system, such as `"iPhone15,2"`. A browser gives only what it
  tells about itself: `"Pixel 7"` in Chrome on Android, otherwise the platform, such as `"macOS"`.
- `getLocale()` is the language without its region: `"en"`, `"fr"`.
- `getSafeAreaInsets()` gives `{ top, right, bottom, left }`: the space that system bars cover.
- `getAppVersion()`, `getAppBuildNumber()` and `getBundleId()` give the values of `perry.toml`.

## Clipboard

The clipboard belongs to `perry/ui`:

```typescript
{{#include ../../examples/ui/events/snippets.ts:clipboard}}
```

## Share, vibrate, network {#more}

```typescript,no-test
import { shareUrl, hapticPlay, networkOnChange, networkStopOnChange } from "perry/system";

shareUrl("https://example.com", "Have a look");   // opens the share sheet
hapticPlay("success");

const id = networkOnChange((connected, type) => { // type: "wifi", "cellular", "ethernet", "none", "unknown"
  console.log(connected, type);
});
networkStopOnChange(id);
```

Where the network state cannot be read, `networkGetStatus` answers `true` and `"unknown"`.

`hapticPlay` takes `"success"`, `"warning"`, `"error"`, `"light"`, `"medium"`, `"heavy"`, `"click"`,
`"selection"`, `"directionUp"`, `"directionDown"`, `"start"` or `"stop"`.

`appGroupSet` and `appGroupGet` share strings with the widgets and extensions of the same app group.

## Links that open the app {#deep-links}

Declare the links in `package.json`; Perry writes them into the iOS and Android projects:

```json
{
  "perry": {
    "deepLinks": {
      "schemes": ["myapp"],
      "universalLinks": { "ios": ["example.com"], "android": ["example.com"] }
    }
  }
}
```

```typescript,no-test
import { appOnOpenUrl } from "perry/system";

appOnOpenUrl((url, source) => {   // source: "cold-start" or "foreground"
  console.log(url, source);
});
```

Register the handler when the program starts, and it also gets the link that started the app.
`appGetLaunchUrl()` returns that link, or `""`.

For `https://` links your domain must serve `/.well-known/apple-app-site-association` (iOS) and
`/.well-known/assetlinks.json` (Android). Without them the link opens in the browser.
