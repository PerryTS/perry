# iPhone and iPad

Perry builds iOS apps from the same `perry/ui` program as on the desktop. They run on iOS 17 and later.

You need a Mac with Xcode, not only its command line tools. On another computer, `perry run ios --remote` builds on Perry's server.

```bash
perry run ios        # a simulator or a connected device
```

If there are several devices, Perry asks which one. To build without starting:

```bash
perry compile app.ts -o app --target ios-simulator
perry compile app.ts -o app --target ios
```

```typescript
{{#include ../../examples/platforms/ui/ios_app.ts:ios-app}}
```

## Your own iPhone

Run `perry setup ios` once. It saves your Apple team, certificate and profile, and `perry run ios` then signs the app for the
connected device. `perry publish ios` sends it to TestFlight or the App Store. `[ios]` in
[`perry.toml`](../cli/perry-toml.md#apple) has the name, version and permissions of the app.

`perry run` passes the variables of your shell that start with `PERRY_` to the app, and no others.

## Files and splash screen

Perry puts the folders `assets/` and `logo/` of your project into the app; read them with a relative path. The picture
that shows while the app starts comes from [`splash`](../cli/package-json.md#splash).

## What is different from the desktop

- No menu bar, toolbar, tray, second window, sheet, table or keyboard shortcuts.
- No `onHover`. Use `widgetSetOnClick` for a tap.
- When the keyboard opens, the window makes room and scrolls to the text field.
- [Home-screen widgets](../widgets/overview.md) are a separate program.

## Fit the size of the window {#adaptive-layouts}

On an iPad your app can share the screen. `perry/ios` tells how much room there is, now and after each change:

```typescript,no-test
import { getLayoutEnvironment, onLayoutChange, offLayoutChange } from "perry/ios";

const now = getLayoutEnvironment();
console.log(now.width, now.horizontalSizeClass, now.windowMode);

const id = onLayoutChange((layout) => {
  if (layout.horizontalSizeClass === "compact") {
    // little room: show one column
  }
  console.log(layout.safeAreaTop, layout.safeAreaRight);
});

offLayoutChange(id);
```

The callback also runs once at the start. The object has the size, orientation, size classes, window mode and the parts
that the camera or the round corners cover (`safeArea…`).

## Ask Apple's language model {#foundation-models}

On devices with Apple Intelligence, `perry/ios` asks the model on the device:

```typescript,no-test
import {
  foundationModelAvailability, createLanguageModelSession, respond, destroyLanguageModelSession,
} from "perry/ios";

if (foundationModelAvailability() === "available") {
  const session = createLanguageModelSession("Answer in one short sentence.");
  try {
    console.log(await respond(session, "Why is the sky blue?"));
  } finally {
    destroyLanguageModelSession(session);
  }
}
```

A session remembers the conversation. `respond` gives text only and rejects if the model fails. A program that
imports `perry/ios` needs Xcode 26 or later to build, and still runs on older devices, where the model is not available.

## Games {#game-loop}

With `--features ios-game-loop` a native library draws the screen instead of `perry/ui`. The library exports
`perry_scene_will_connect(scene)`. iOS calls it twice: first with a null scene, which the library must ignore, then
with the `UIWindowScene` in which it creates its window.
