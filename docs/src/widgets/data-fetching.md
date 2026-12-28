# Loading data

`provider` loads what a [widget](overview.md) shows. The system calls it when the widget is added and when its data
is too old.

```typescript
{{#include ../../examples/widgets/snippets.ts:weather-provider}}
```

The fields of an entry must match `entryFields`. Return several entries to show them one after the other without
loading again.

If the function throws, the widget shows its `placeholder`. To show something better, check for the error and return
an entry of your own.

## How often {#reload-policies}

`reloadPolicy: { after: { minutes: 30 } }` asks for the next load. The system may wait longer.

| Platform | Without it | At least |
|---|---|---|
| iOS, watchOS | 30 minutes | 15 minutes |
| Android | 30 minutes | 30 minutes |
| Wear OS | 60 minutes | 15 minutes |

**Write the number directly into the `return`.** Perry reads it while it compiles; a variable or a calculation is ignored
with a warning. A widget has only one interval: with several numbers, the smallest counts for all. A number that is
too small is raised, also with a warning.

On a watch, ask for an hour or more.

## Data from your app {#shared}

A widget runs apart from the app and cannot see its variables. To give it a value such as a login token, the app
writes it into a shared store:

```typescript,no-test
import { appGroupSet } from "perry/system";

appGroupSet("auth_token", token);
```

The widget names the store in `appGroup` and reads it with `sharedStorage`:

```text
Widget({
  kind: "DashboardWidget",
  appGroup: "group.com.example.shared",
  provider: async () => {
    const token = sharedStorage("auth_token");
    // fetch with the token …
  },
  // …
});
```

For the app, set the same name in `perry.toml`, and add the App Group to both targets in Xcode:

```toml
[ios]
app_group = "group.com.example.shared"
```

**This works on Apple systems only.** On Android and Wear OS `appGroupSet` does nothing. The widget reads the
`SharedPreferences` named `perry_shared`, which only Kotlin code of your own can fill.
