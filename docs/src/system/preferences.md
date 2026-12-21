# Preferences

Store and retrieve user preferences using the platform's native storage.
Every snippet below is excerpted from
[`docs/examples/system/snippets.ts`](../../examples/system/snippets.ts) — CI
links it on every PR.

## Usage

`preferencesSet(key, value)` accepts strings **or** numbers, and a native
program reads back the same type. `preferencesGet(key)` returns `string | number | undefined`:

```typescript
{{#include ../../examples/system/snippets.ts:preferences}}
```

## Platform Storage

| Platform | Backend |
|----------|---------|
| macOS, iOS, tvOS, visionOS, watchOS | NSUserDefaults |
| Android | SharedPreferences |
| Windows | `%APPDATA%\Perry\<program>\prefs.ini` |
| Linux | `~/.config/perry/apps/<program>/prefs.ini` |
| Web | localStorage |

Preferences persist across app launches. They are not encrypted — use
[Keychain](keychain.md) for sensitive data.

## Next Steps

- [Keychain](keychain.md) — Secure storage
- [Overview](overview.md) — All system APIs
