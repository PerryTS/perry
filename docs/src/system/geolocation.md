# Location and photos

Ask where the device is, and let the user pick images. Both work on iOS, macOS and Android; elsewhere the
location fails with `"unsupported-platform"` and the picker answers with an empty list.

## Location

```typescript,no-test
import { geolocationGetCurrent } from "perry/system";

geolocationGetCurrent(
  (lat, lng, accuracy, timestampMs) => console.log(`${lat}, ${lng} (±${accuracy} m)`),
  (message) => console.error("no location:", message),
);
```

Exactly one of the two functions is called. Common messages are `"permission-denied"`, `"no-location"` and
`"no-provider-available"`.

| Function | What it does |
|---|---|
| `geolocationWatch(cb)` | Calls `cb(lat, lng, accuracy, timestampMs)` when the device moves. Returns an id. |
| `geolocationStopWatch(id)` | Ends that watch. |
| `geolocationRequestPermission(cb)` | Asks the user and calls `cb` with `"granted"`, `"denied"`, `"restricted"` or `"unsupported-platform"`. |

The app must declare that it uses the location, or the system refuses without asking:

- iOS, and sandboxed apps on macOS: `NSLocationWhenInUseUsageDescription` in `Info.plist`;
- Android: `android.permission.ACCESS_FINE_LOCATION` or `ACCESS_COARSE_LOCATION` in `AndroidManifest.xml`.

## Pick images

```typescript,no-test
import { imagePickerPick } from "perry/system";

imagePickerPick(5, true, (paths) => {   // at most 5, several allowed
  for (const path of paths) console.log(path);
});
```

`paths` holds full file paths that `node:fs` can read, and is empty if the user cancelled. No permission is
needed on iOS, macOS and Android 13 or later. On Android the images are copied into the cache folder of the
app; the photo picker there takes at most 10.

To make an image smaller before you send it, use [`sharp`](../stdlib/other.md#sharp-image-processing).
