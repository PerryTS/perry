# Notifications

Use notifications to tell the user something while they look at another app. A local notification comes
from your program; a push notification comes from your server. The
[support table](overview.md#support) says which platform has which.

```typescript
{{#include ../../examples/system/snippets.ts:notification-send}}
```

The system asks the user for permission: on Android when the app starts, elsewhere at the first
notification. If the user says no, nothing is shown.

## Schedule one

```typescript,no-test
import { notificationSchedule } from "perry/system";

notificationSchedule({
  id: "daily-reminder",
  title: "Water",
  body: "Time for a glass.",
  trigger: { type: "interval", seconds: 3600, repeats: true },
});
```

| `trigger` | Fires | Where |
|---|---|---|
| `{ type: "interval", seconds, repeats? }` | after `seconds`; a repeating one waits at least 60 seconds | macOS, iOS, watchOS, Android |
| `{ type: "calendar", date }` | once, at `date` | macOS, iOS, watchOS, Android |
| `{ type: "location", latitude, longitude, radius }` | when the device enters the circle | iOS |

Write `type` as a literal text. A new notification with the same `id` replaces the old one. On Android the
time is not exact, and the notification also arrives after the app was closed.

Cancel it with its `id`:

```typescript
{{#include ../../examples/system/snippets.ts:notification-cancel}}
```

`notificationSend` always uses the id `"perry_notification"` on Apple systems and Android.

## React to a tap

```typescript
{{#include ../../examples/system/snippets.ts:notification-tap}}
```

`action` is always `undefined`: buttons in a notification are not supported. On Android the handler runs only
if the app was still alive; a tap that starts the app is not delivered.

## Push notifications {#push}

```typescript
{{#include ../../examples/system/snippets.ts:notification-remote}}
```

`notificationRegisterRemote` gives you the device token to send to your server.
`notificationOnReceive` runs when a message arrives while the app is in front.

For a message that arrives in the background, on iOS and Android:

```typescript
{{#include ../../examples/system/snippets.ts:notification-background}}
```

The system waits until your promise is done, about 30 seconds at most on iOS. On Android the process must still
be loaded.

### iOS

Ask for the entitlement in `perry.toml`:

```toml
[ios]
push_notifications = true
# push_environment = "production"  # for the App Store and Ad Hoc; the default is "development"
```

`perry setup ios` and `perry run --target ios` then enable the capability for the App ID.

### Android

The generated project has no Firebase, so `notificationRegisterRemote` only logs a warning. To make push
work, add to the Android project:

1. the Gradle plugin `com.google.gms.google-services` and the dependency
   `com.google.firebase:firebase-messaging`;
2. your `google-services.json`;
3. a `FirebaseMessagingService` that calls `PerryBridge.nativeNotificationToken`,
   `nativeNotificationReceive` and `nativeNotificationBackgroundReceive`.
