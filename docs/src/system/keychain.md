# Keychain

Securely store sensitive data like tokens, passwords, and API keys using the
platform's secure storage. Every snippet below is excerpted from
[`docs/examples/system/snippets.ts`](../../examples/system/snippets.ts) — CI
links it on every PR.

## Usage

```typescript
{{#include ../../examples/system/snippets.ts:keychain}}
```

The free-function API is `keychainSave(key, value)`, `keychainGet(key)` (returns
the stored string, or `undefined` if the key isn't present), and
`keychainDelete(key)`.

## Platform Storage

| Platform | Backend |
|----------|---------|
| macOS, iOS, tvOS, visionOS, watchOS | Security.framework (Keychain) |
| Android | SharedPreferences private to the app (not encrypted) |
| Windows | `%APPDATA%\Perry\<program>\keychain.dat`, encrypted with DPAPI for the Windows user |
| Linux | `~/.local/share/perry/apps/<program>/keychain`, readable only by the user (not encrypted) |
| Web | localStorage (not truly secure) |

> **Android and Linux do not encrypt the values.** They are as private as the
> files of the app or of the user.

> **Older versions kept one plain text file for every program:**
> `~/.local/share/perry/keychain` on Linux and `%APPDATA%\Perry\keychain` on
> Windows. A program reads it until it saves or deletes a secret, and never
> changes it. Delete the file once every program has its own.

> **The keychain is not encrypted on the web.** Values are plain text in
> `localStorage`, readable by any script on the same origin and by anyone with
> access to the browser profile. Do not keep secrets there; keep them on a
> server.

## Next Steps

- [Preferences](preferences.md) — Non-sensitive preferences
- [Notifications](notifications.md) — Local notifications
- [Overview](overview.md) — All system APIs
