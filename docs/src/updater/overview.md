# Updates in your apps

This page is for programs that you ship outside an app store. There are two separate parts:

- [A notice](#a-notice): the program tells its user that a newer version exists. Works on
  macOS, Linux and Windows.
- [An installer](#an-installer): the program downloads the new version, checks its
  signature, replaces itself and starts again. **Works on macOS, and on Linux and Windows for
  a program that is one file.**

App stores update their own apps; on phones, tablets, watches and TVs both parts do nothing.
For updates of Perry itself, see [Updates](../cli/updates.md).

## A notice

Say in `package.json` where new versions are published:

```json
{
  "name": "myapp",
  "version": "1.2.3",
  "perry": {
    "update": {
      "source": "npm",
      "package": "myapp",
      "command": "self-update"
    }
  }
}
```

Then ask for the newest version from your own code, after the real work is done:

```typescript,no-test
import {
  embeddedCheckHeaders,
  embeddedCheckUrl,
  embeddedRefreshDue,
  recordEmbeddedResponse,
} from "perry/updater";

async function checkForUpdates(): Promise<void> {
  if (!embeddedRefreshDue()) return;               // asked not long ago
  const url = embeddedCheckUrl(process.env.GH_TOKEN);
  if (!url) return;                                // nothing to ask

  const headers: Record<string, string> = {};
  for (const line of embeddedCheckHeaders().split("\n").filter(Boolean)) {
    const at = line.indexOf(": ");
    headers[line.slice(0, at)] = line.slice(at + 2);
  }
  const response = await fetch(url, { headers });
  if (response.ok) recordEmbeddedResponse(await response.text());
}
```

If there is a newer version, the next start prints this on stderr:

```text
Update available: myapp 1.2.3 → 1.4.0
  Run `myapp self-update` to update
```

Without the call to `checkForUpdates` the notice never appears. Perry does not write the
`self-update` command for you; leave `command` out if your program has none.

### Settings of the notice

They stand in `perry.update` of `package.json`, or in `[update]` of `perry.toml`, which wins.

| package.json | perry.toml | Default | What it does |
|---|---|---|---|
| `source` | `source` | required | `npm`, `gh-releases`, `gh-registry` (GitHub Packages) or `custom` |
| `package` | `package` | | Package name, for `npm` and `gh-registry` |
| `url` | `url` | | Address, for `gh-releases` and `custom`. `custom` answers `{"version": "1.4.0"}` |
| `registry` | `registry` | npm | Another npm registry |
| `tag` | `tag` | | Pattern of the release tags, for `gh-releases` |
| `command` | `command` | none | Command that the notice names |
| `checkInterval` | `check_interval_hours` | `24` | Hours between two questions |
| `notifyInterval` | `notify_interval_hours` | `24` | Hours between two notices about the same version |
| `binName` | `bin_name` | name of the program | Name in the notice |
| `appId` | `app_id` | `binName` | Name of the directory with the stored answer |
| `skipEnv` | `skip_env` | none | Variable with which your users turn the check off |
| `enabled` | `enabled` | `true` | `false` builds the program without the check |

The version is that of `perry.toml` or `package.json`. An address must begin with
`https://`, except on this computer. A wrong or missing setting stops the build.

The program does not ask and prints nothing when stderr is not a terminal, in CI, when
`PERRY_NO_UPDATE_CHECK`, `NO_UPDATE_NOTIFIER` or your `skipEnv` variable is set, or while it
runs your `command`. The stored answer is `update-check.json` in the cache directory of the
user: `~/Library/Caches/<appId>`, `~/.cache/<appId>` or `%LOCALAPPDATA%\<appId>`. It may be
deleted.

## An installer

`perry/updater` is part of Perry and does the whole update; there is nothing to install. A
project with its own copy of the older `@perry/updater` can keep it, or delete it and import
the same names from `perry/updater`.

| System | What it replaces |
|---|---|
| macOS | a single program. For a whole `.app`, see [your own installer](#your-own-installer) |
| Linux | a single program or an AppImage, not a directory |
| Windows | a single program, not a directory |

It writes only where the user may write, so not to `/Applications` of another user, to
`C:\Program Files` or to system directories. There `download` stops at once with an error that
names the folder; it never asks for more rights. It has no partial downloads and no channels
such as "beta".

It replaces the program and nothing beside it, on every system. The folder
`<program>.perry-native` of a program with [native addons](../packages/porting.md#native-addons)
stays as it is, and the new version refuses an addon that it was not built with. Use an
installer for a release that changes an addon. Only a whole `.app` on macOS contains the folder.

### 1. Make a key pair

```bash
perry updater keygen --output kp.json
```

Put the public key into the program. Never publish the secret key: with it, anybody can make
an update that your users accept.

### 2. Sign each release

```bash
perry updater sign --binary myapp-darwin-aarch64 --version 1.4.0 --secret-key kp.json
```

It prints the fields for the manifest. `perry updater verify` checks them. In CI, pass the key
with `--secret-key-b64`.

### 3. Publish the manifest

A JSON file at an `https://` address, with one entry for each system:

```json
{
  "schemaVersion": 2,
  "version": "1.4.0",
  "pubDate": "2030-01-31T10:00:00Z",
  "notes": "Bug fixes",
  "platforms": {
    "darwin-aarch64": {
      "url": "https://example.com/myapp-1.4.0-darwin-aarch64",
      "sha256": "0123456789abcdef...",
      "signature": "base64...",
      "size": 12345678
    }
  }
}
```

The systems are `darwin-aarch64`, `darwin-x86_64`, `linux-x86_64`, `linux-aarch64`,
`windows-x86_64` and `windows-aarch64`. `perry/updater` accepts only `schemaVersion` 2, whose
signature covers the SHA-256 and the version. `size` is required: a download that is longer or
shorter is refused, and so is a program of more than 1 GiB.

### 4. Check and install

```typescript
{{#include ../../examples/updater/snippets.ts:update}}
```

`checkForUpdate` returns `null` when there is nothing newer or no entry for this system. Every
address must begin with `https://`, except on this computer.

`initUpdater` notices when a new version crashes again and again while it starts, and puts the
old one back. The settings are `crashLoopThreshold` (default 2), `healthCheckMs` (default one
minute: after that the version counts as good) and `autoRollback`. `markHealthy()` says at once
that the version works.

Start the program with the variable `PERRY_APP_ID` set to a fixed name. Otherwise a renamed
program loses the memory of its last update.

### If something goes wrong

The old version is copied to `<program>.prev` first, and the new one then takes its place in
one step. If the power fails in between, one of the two is in place, whole. If the system
refuses to start the new version, the old one comes back at once. Do not use a network drive.

On Windows, copies that are still open go on with the old version, and `initUpdater` deletes
their file at a later start. A disk without hard links, such as FAT, needs two steps: if the
power fails between them, rename `<program>.prev` back.

## Your own installer

`perry/updater` also has the parts of the update. `installUpdate` replaces a whole `.app` when
the new one is unpacked beside it:

```typescript
{{#include ../../examples/updater/snippets.ts:imports-low-level}}
```

| Function | Returns |
|---|---|
| `compareVersions(current, other)` | `-1`: `other` is newer, `0`: equal, `1`: older, `-2`: not a version |
| `verifyHash(file, sha256)` | `1`: correct, `0`: not |
| `verifySignatureV2(file, signature, publicKey, version)` | the same, for a signature of `perry updater sign` |
| `computeFileSha256(file)` | the hash, or `""` |
| `installUpdate(staged, target)`, `performRollback(target)` | `1`: done, `0`: failed and nothing changed |
| `relaunch(program)` | process number, or `-1` |
| `getExePath()` | the program, its `.app` on macOS, or its AppImage on Linux |
| `getBackupPath()`, `getSentinelPath()` | where the old version and the note about the last update are |
| `writeSentinel(path, text)`, `clearSentinel(path)` | `1`: done, `0`: failed |
| `readSentinel(path)` | the text |

Check the file, then install and start it:

```typescript
{{#include ../../examples/updater/snippets.ts:verify-file}}
```

```typescript
{{#include ../../examples/updater/snippets.ts:install-and-relaunch}}
```
