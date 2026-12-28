# Background tasks

`perry/background` asks the system to wake your app later, for example to fetch new data. The system decides
the exact moment.

```typescript,no-test
import { registerTask, schedule } from "perry/background";

registerTask("com.example.refresh", async () => {
  await syncOrders();
});

schedule(
  "com.example.refresh",
  "appRefresh",
  Date.now() + 60_000,   // not before
  true,                  // needs a network
  false,                 // needs a charger
);
```

| Function | What it does |
|---|---|
| `registerTask(id, handler)` | Says what to run for `id`. On iOS and tvOS call it at the top level of the program, before the app starts. |
| `schedule(id, kind, earliestStartMs, requiresNetwork, requiresCharging)` | Asks for one run. `kind` is `"appRefresh"` (short, about 30 seconds on iOS) or `"processing"` (some minutes). `0` means as soon as possible. A second call for the same `id` replaces the first. |
| `cancel(id)` | Takes the request back. |

To repeat a task, call `schedule` again inside the handler. Keep handlers short: a promise that takes long can
miss the time that the system gives.

## Where it works

| Platform | Runs while the app is closed? |
|---|---|
| iOS, visionOS, Android | yes |
| watchOS | yes, only `"appRefresh"`; the network and charger wishes are hints |
| tvOS | only while the box is on |
| macOS | no, only while the app runs; the charger wish is a hint |
| Windows, Linux, web | **not supported**: the calls do nothing |

On Windows and Linux use `setInterval()` while the program runs, or set up a systemd timer or a Windows
scheduled task when you install the program.

## Setup

iOS, tvOS and visionOS refuse an id that is not in `Info.plist`, without an error message:

```xml
<key>BGTaskSchedulerPermittedIdentifiers</key>
<array>
  <string>com.example.refresh</string>
</array>
```

On Android the project that Perry generates already has `androidx.work:work-runtime-ktx`. Add it if you use a
Gradle project of your own.
