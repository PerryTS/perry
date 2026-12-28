# perry.toml

`perry.toml` stands next to `package.json` and describes your app: its name, version and icon, and how it is built,
signed and published on each platform. A command-line program can do without it. How packages are compiled is set in
[package.json](package-json.md) instead.

```toml
[project]
name = "my-app"
version = "1.2.0"
entry = "src/main.ts"
bundle_id = "com.example.myapp"

[project.icons]
source = "assets/icon.png"

[ios]
deployment_target = "17.0"
distribute = "testflight"
```

`perry init` writes a first version. A flag on the command line counts most, then an
[environment variable](environment.md), then `perry.toml`, then [your own settings](#global). If `perry.toml` and
`package.json` say different things, `perry.toml` wins.

Never put a password into this file: use [environment variables](environment.md#publish-and-sign) for that.

## `[project]`

| Field | Default | Meaning |
|---|---|---|
| `name` | name of the folder | Also the name of the program. |
| `display_name` | `name` | The name that users see. |
| `version` | `"1.0.0"` | |
| `build_number` | `1` | See [Build number](#build-number). |
| `description` | | |
| `entry` | `src/main.ts`, then `main.ts` | The first file. |
| `bundle_id` | `com.perry.<name>` | The identity of the app in stores. |
| `icons.source` | | A PNG or JPG. Perry makes all sizes from it. |

`[app]` is another name for `[project]`, without `display_name`. If both have a field, `[app]` wins.

## `[build]`

| Field | Default | Meaning |
|---|---|---|
| `march` | fixed for each target | The oldest processor that must run the program: a name such as `"x86-64-v2"` or `"apple-m2"`, `"native"` for this machine, or `"generic"` for all. The same as `--march`. |
| `native_tuning` | | `true` is `march = "native"`, `false` is `"generic"`. |
| `debug` | `false` | Compiles faster, runs slower. The same as `--debug`. |

A program built with `"native"` may not start on another computer. `perry init` also writes `out_dir`; nothing
reads it, so use `-o` to choose the output.

## `[compile]`

`embed` is a list of files, folders or patterns to put inside the program, see [Embedding files](embedding.md).

## `[perry]`

| Field | Type | Default | Description |
|-------|------|---------|-------------|
| `eval` | string | `"defer"` | `"error"` refuses `eval` and `Function` with a text known only at run time. See [Refusing code run from text](../language/limitations.md#refusing-eval). |
| `dynamicImport` | string | `"defer"` | `"error"` is `--strict-dynamic-import`. |
| `strict` | bool | `false` | Turns on both of the above and `--strict-unimplemented`. |
| `jsx` | string or table | — | How JSX is compiled, see [`jsx`](package-json.md#jsx). |
| `cacheDir` | string | `node_modules/.cache/perry` | See [Cache directory](cache-dir.md). |

## `[update]`

The update notice of your own app. The fields are in
[Updates in your apps](../updater/overview.md#settings-of-the-notice).

## Apple platforms {#apple}

`[macos]`, `[ios]`, `[visionos]`, `[tvos]` and `[watchos]` share most fields:

| Field | Where | Meaning |
|---|---|---|
| `bundle_id` | all | Instead of the one in `[project]`. |
| `display_name` | macOS, iOS, tvOS | |
| `entry` | all but macOS | Another first file for this platform. |
| `deployment_target` | all but macOS | The oldest system version: `"17.0"` on iOS, `"1.0"` on visionOS. |
| `minimum_os` | macOS | The same for macOS. |
| `distribute` | all | How to publish, see below. |
| `encryption_exempt` | all | `true` answers Apple's question about encryption with "none". |
| `app_group` | all | The name of the store that the app shares with its [widgets](../widgets/data-fetching.md#shared). |
| `info_plist` | all but macOS | More keys for `Info.plist`, as a table of texts. |
| `signing_identity`, `team_id` | all | |
| `certificate`, `provisioning_profile` | macOS, iOS, visionOS | Paths of the `.p12` and `.mobileprovision` files. |
| `key_id`, `issuer_id`, `p8_key_path` | macOS, iOS, visionOS | The key for App Store Connect. |

What is missing for signing comes from [your own settings](#global) and the macOS keychain.

### Only `[ios]`

| Field | Default | Meaning |
|---|---|---|
| `device_family` | both | `["iphone", "ipad"]` |
| `orientations` | `["portrait"]` | `portrait`, `portrait-upside-down`, `landscape-left`, `landscape-right` |
| `capabilities` | | Such as `["push-notification"]` |
| `push_notifications` | `false` | See [Push notifications](../system/notifications.md#push). |
| `push_environment` | `"development"` | `"production"` for the App Store. |

`distribute` is `"appstore"`, `"testflight"` or `"development"`.

### Only `[macos]`

| Field | Meaning |
|---|---|
| `category` | A category of the App Store, such as `"public.app-category.productivity"`. |
| `entitlements` | A list, such as `["com.apple.security.network.client"]`. |
| `installer_certificate` | The `.p12` that signs the `.pkg`. |
| `notarize_certificate`, `notarize_signing_identity` | The second certificate for `"both"`. |

`distribute` is `"appstore"`, `"notarize"` for an app that you give out yourself, or `"both"`. `"both"` makes two
builds and needs two certificates: one for the store and a "Developer ID" one.

## `[android]`

| Field | Meaning |
|---|---|
| `package_name` | Instead of the `bundle_id` of the project. |
| `min_sdk`, `target_sdk` | Texts, such as `"26"`. |
| `version_code` | The number for Google Play. Without it Perry makes one from `build_number`. It must grow with each upload. |
| `permissions` | Such as `["INTERNET", "CAMERA"]`. |
| `distribute` | `"playstore"` |
| `keystore`, `key_alias` | The file and the key that sign the app. |
| `google_play_key` | The JSON file of the Google service account that uploads. |
| `entry` | Another first file for Android. |

## `[linux]` and `[windows]`

| Field | Meaning |
|---|---|
| `linux.format` | `"appimage"`, `"deb"` or `"rpm"` |
| `linux.category`, `linux.description` | For the menu of the desktop. |
| `linux.libc` | The C library to build for. |
| `windows.gcloud_kms_key`, `gcloud_kms_cert`, `gcloud_service_account` | Sign with a key in Google Cloud. |

## `[i18n]`

`locales`, `default_locale` and the table `[i18n.currencies]`, see [Translating your app](../i18n/overview.md). A
field `dynamic` is accepted but does nothing: the language is chosen when the program starts.

## `[publish]`

| Field | Meaning |
|---|---|
| `server` | Another build server than `https://hub.perryts.com`. |
| `exclude` | Files and folders that are not uploaded. A bare name means one at the top of the project. |
| `include` | Files to upload although Perry would leave them out. `exclude` counts more. |

`perry publish`, and `perry run` on a remote machine, upload your project. They leave out symbolic links, `.env` and
`.env.*`, `.npmrc`, files with keys and certificates (`.pem`, `.key`, `.p12`, `.pfx`, `.crt`, `.cer`, `.der`, `.jks`,
`.keystore`) and `service-account*.json`. If the build needs one of them, name its exact path in `include`; you then
give that secret to the build server. The upload contains `.perry/publish-manifest.json`, a list of what was sent.

The table `[release_notes]` has one text for each language.

## `[audit]` and `[verify]`

| Field | Default | Meaning |
|---|---|---|
| `audit.fail_on` | `"C"` | `perry audit` fails below this grade: `A`, `A-`, `B`, `C`, `D`, `F`. |
| `audit.severity` | `"all"` | Show only `critical`, `high`, `medium` or `low`. |
| `audit.ignore` | | A list of rules to leave out. |
| `verify.url` | `https://verify.perryts.com` | The server for `perry verify`. |

## Which app identity is used

The first one that exists counts:

- **iOS:** `[ios]`, `[app]`, `[project]`, `[macos]`, then `bundleId` in `package.json`;
- **macOS:** `[macos]`, `[app]`, `[project]`, then `bundleId` in `package.json`;
- **Android:** `package_name` in `[android]`, then `bundle_id` in `[ios]`, `[macos]`, `[app]`, `[project]`.

Without any, it is `com.perry.<name>`.

## Build number {#build-number}

Stores want a new number for each upload. `perry publish` adds 1 to `build_number` for iOS, Android and the Mac App
Store and writes it into `perry.toml`. It does not do so for `distribute = "notarize"`.

## Your own settings: `~/.perry/config.toml` {#global}

This file belongs to you and not to a project. `perry setup ios`, `perry setup android` and `perry setup macos` ask
for what is needed and write it here and into `perry.toml`.

```toml
license_key = "perry-xxxxxxxx"
default_target = "macos"

[apple]
team_id = "ABCDE12345"
key_id = "KEYID123"
issuer_id = "issuer-uuid-here"
p8_key_path = "/Users/me/.perry/AuthKey.p8"

[android]
keystore_path = "/Users/me/.perry/release.keystore"
key_alias = "my-key"
google_play_key_path = "/Users/me/.perry/play-service-account.json"
```

[Telemetry](telemetry.md) and [Updates of Perry](updates.md) have their settings here too.

In CI there is no such file. Set the [variables for signing](environment.md#publish-and-sign) as secrets, and run
`perry publish ios`.
