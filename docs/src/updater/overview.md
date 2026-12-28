# Updates in your apps

This page is for programs that you ship outside an app store. There are two separate parts:

- [A notice](#a-notice): the program tells its user that a newer version exists. Works on
  macOS, Linux and Windows.
- [An installer](#an-installer): the program downloads the new version, checks its
  signature, replaces itself and starts again. **Works on macOS, and on Linux for a program
  that is one file. It does not install on Windows.**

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

The package `@perry/updater` does the whole update. **It is not on npm**: copy
[`packages/perry-updater`](https://github.com/PerryTS/perry/tree/main/packages/perry-updater)
from Perry's repository into your project.

| System | What it replaces |
|---|---|
| macOS | a single program, or a whole `.app` |
| Linux | a single program or an AppImage, not a directory |
| Windows | nothing: the installation fails and leaves the old version in place |

It writes only where the user may write, so not to `/Applications` of another user or to
system directories. It has no partial downloads and no channels such as "beta".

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
`windows-x86_64` and `windows-aarch64`. Use `schemaVersion` 2: its signature covers the
SHA-256 and the version. Version 1 signs only the SHA-256, so an attacker could offer an old
program under a new number.

### 4. Check and install

```typescript,no-test
import { checkForUpdate, initUpdater } from "@perry/updater";

await initUpdater();      // early in the program: goes back if the new version crashes

const update = await checkForUpdate({
  manifestUrl: "https://updates.example.com/myapp.json",
  publicKey: "BASE64_ED25519_PUBKEY",
  currentVersion: "1.4.0",
});
if (update !== null) {
  await update.download((done, total) => console.log(`${done} of ${total}`));
  await update.installAndRelaunch();   // ends this process
}
```

`checkForUpdate` returns `null` when there is nothing newer or no entry for this system.

`initUpdater` notices when a new version crashes again and again while it starts, and puts the
old one back. The settings are `crashLoopThreshold` (default 2), `healthCheckMs` (default one
minute: after that the version counts as good) and `autoRollback`. `markHealthy()` says at once
that the version works.

Start the program with the variable `PERRY_APP_ID` set to a fixed name. Otherwise a renamed
program loses the memory of its last update.

### If something goes wrong

The old version is copied to `<program>.prev` first, and the new one then takes its place in
one step. If the power fails in between, one of the two is in place, whole. Do not run two
updates at the same time, and do not use a network drive.

## Your own installer

The functions that `@perry/updater` uses are in `perry/updater`:

```typescript
{{#include ../../examples/updater/snippets.ts:imports-low-level}}
```

| Function | Returns |
|---|---|
| `compareVersions(current, other)` | `-1`: `other` is newer, `0`: equal, `1`: older, `-2`: not a version |
| `verifyHash(file, sha256)` | `1`: correct, `0`: not |
| `verifySignatureV2(…)`, `verifySignature(…)` | the same, for a manifest of version 2 or 1 |
| `computeFileSha256(file)` | the hash, or `""` |
| `installUpdate(staged, target)`, `performRollback(target)` | `1`: done, `0`: failed and nothing changed |
| `relaunch(program)` | process number, or `-1` |
| `getExePath()` | the program, its `.app` on macOS, or its AppImage on Linux |
| `getBackupPath()`, `getSentinelPath()` | where the old version and the note about the last update are |
| `writeSentinel(path, text)`, `clearSentinel(path)` | `1`: done, `0`: failed |
| `readSentinel(path)` | the text |

Check the file, then install and start it. This example has a manifest of version 1:

```typescript
{{#include ../../examples/updater/snippets.ts:verify-file}}
```

```typescript
{{#include ../../examples/updater/snippets.ts:install-and-relaunch}}
```
