# macOS

Perry builds programs and apps for macOS 13 and later. You need Apple's command line tools:
`xcode-select --install`.

```bash
perry compile app.ts -o app
./app
```

A program that uses [`perry/ui`](../ui/overview.md) also gets `app.app`, the bundle that macOS needs for a Dock icon
and for notifications. Start that one: `open app.app`. With `-o App.app` Perry writes only the bundle.

```typescript
{{#include ../../examples/platforms/macos_system.ts:macos-system}}
```

## Name and icon

The name of the app is `display_name` or `name` in [`perry.toml`](../cli/perry-toml.md), else the name of the output file. Put the
icon in `assets/AppIcon.icns`. Perry copies the whole folder `assets/` into the bundle.

## Sign and publish

`perry publish` builds the app on Perry's server, signs it, and uploads it to the App Store or downloads it for you.
It takes the certificate from your keychain. `[macos]` in [`perry.toml`](../cli/perry-toml.md#only-macos) says which
way you want.

To do it by hand for an app that you give out yourself:

```bash
codesign --sign "Developer ID Application: Your Name" app.app
```

And for the App Store:

```bash
codesign --sign "3rd Party Mac Developer Application: Your Name" app.app
productbuild --sign "3rd Party Mac Developer Installer: Your Name" --component app.app /Applications app.pkg
```

## Only on macOS

- [`widgetSetMaxWidth`](../ui/layout.md#size) (also on the web) and
  [colours for light and dark mode](../ui/styling.md#appearance-adaptive-colors-macos)
- `textfieldSetSelectionRange` and `buttonSetFontFamily`
- Several `perry/system` functions; [System](../system/overview.md) says where each works
