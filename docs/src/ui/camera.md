# Camera

`CameraView` shows the live picture of the camera in your app, and can tell you the colour at a point. It
works on **iOS, visionOS, Android, Linux and the web** (`--target web`). On macOS, Windows, tvOS and
watchOS it is not supported: the view stays empty and `cameraSampleColor` returns `-1`.

```ts
{{#include ../../examples/ui/camera/snippets.ts:imports}}
```

```ts
{{#include ../../examples/ui/camera/snippets.ts:quick-example}}
```

The camera starts only with `cameraStart`. The user must allow it; a phone and a browser ask by
themselves. On the web the page must come from HTTPS or from `localhost`.

| Function | What it does |
|---|---|
| `CameraView()` | Creates the view |
| `cameraStart(view)`, `cameraStop(view)` | Turn the camera on and off |
| `cameraFreeze(view)`, `cameraUnfreeze(view)` | Stop the picture and go on, with the camera still on |
| `cameraSampleColor(x, y)` | The colour at a point, or `-1` without a picture |
| `cameraSetOnTap(view, cb)` | Runs `cb(x, y)` when the user taps the picture |
| `cameraRegisterFrameCallback(view, cb)` | Gives you each picture as RGB bytes, three for each pixel |

Points go from 0 to 1 in both directions, so `cameraSampleColor(0.5, 0.5)` is the middle. A colour is
`red * 65536 + green * 256 + blue`; the example shows how to take it apart.

To let the user take or choose a photo, use the
[photo picker](../system/geolocation.md) instead. For the microphone, see [Audio](../system/audio.md).
