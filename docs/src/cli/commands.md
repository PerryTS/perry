# CLI Commands

`perry -h` lists the commands. `perry <command> -h` shows the common flags of a command,
and `perry <command> --help` all of them.

| Build | |
|---|---|
| [`init`](#init) | Create a new project |
| [`compile`](#compile) | Compile TypeScript to a native program |
| [`run`](#run) | Compile a program and run it |
| [`dev`](#dev) | Rebuild and restart the program when a file changes |
| [`target`](#target) | Install the libraries to build for another platform |
| [`cache`](#cache) | Show or clear the build cache |

| Check | |
|---|---|
| [`check`](#check) | Check that Perry can compile your code |
| [`doctor`](#doctor) | Check that this computer has what Perry needs |
| [`explain`](#explain) | Explain an error code |
| [`audit`](#audit) | Scan your source for security problems |
| [`verify`](#verify) | Check a compiled program |
| [`lock`](#lock) | Record and check the hashes of native libraries |

| Publish | |
|---|---|
| [`setup`](#setup) | Set up signing keys and platform tools |
| [`publish`](#publish) | Build, sign and publish your app |
| [`appstore`](#appstore) | Edit the release notes of your app |
| [`login`](#login) | Log in to your Perry account |
| [`updater`](#updater) | Sign updates for your own app |

| Tools | |
|---|---|
| [`install`](#install) | Install npm packages after a malware scan |
| [`types`](#types) | Write Perry's type definitions into your project |
| [`i18n`](#i18n) | Collect the texts of your app for translation |
| [`native`](#native) | Create and check packages that wrap a native library |
| [`widget`](#widget) | Create a home-screen widget |
| [`update`](#update) | Update Perry |

Every command also takes the [global options](flags.md#global-options), such as `-v` and
`-q`. Projects are configured in [`perry.toml`](perry-toml.md).

## init

Creates a project: `perry.toml`, `package.json`, `tsconfig.json`, `.gitignore` and
`src/main.ts`.

```bash
perry init my-project
```

`--name <NAME>` sets a name other than the directory's.

## compile

Compiles a TypeScript file and everything it imports to one native program.
`perry build` is the same command.

```bash
perry compile main.ts -o app
perry main.ts -o app                         # the same, shorter
perry compile main.ts -o app --target linux
```

| Flag | What it does |
|---|---|
| `-o, --output <PATH>` | Where to write the program; a directory for `--target web`. Perry creates missing folders |
| `--target <TARGET>` | [Platform](flags.md#targets) to build for (default: this computer) |
| `--debug` | Build faster, for a slower program |
| `--debug-symbols` | Keep function names and line numbers for debuggers and crash reports |
| `--type-check` | Check types with the project's own TypeScript before compiling |
| `--embed <PATTERN>` | Put a file, directory or glob pattern [inside the program](embedding.md) |
| `--no-cache` | Compile everything again instead of reusing earlier results |

All flags are in [Compiler Flags](flags.md).

In a terminal, a compile that takes more than a second shows one line with the step, the
percentage done and the time so far. `perry run` and `perry dev` show it too:

```text
Compiling  [#############-----------]  58%  optimizing 9/15  1:12
```

The percentage stands still while Perry analyzes the whole program; the step count next
to it keeps rising. After a minute Perry says how to compile without that analysis. Warnings and errors appear above the line, a repeated warning once.

- `-v` shows the time and memory of each phase instead, to see why a compile is slow,
  and the messages of the linker and other tools. `-vv` shows every step. If a tool
  fails, Perry always shows its messages.
- `-q` shows only errors.
- With `TERM=dumb`, or when the output goes to a file or a pipe, Perry prints
  its steps as plain lines. `PERRY_CODEGEN_PROGRESS=1` prints those of code generation in
  a terminal too.

After a compile of more than 30 seconds, Perry suggests [`--debug`](flags.md#debug-builds).

## run

Compiles a program and runs it, on this computer or on a device.

```bash
perry run                        # the entry file of the project
perry run src/main.ts
perry run ios                    # a simulator or a connected device
perry run web                    # serve the page and open the browser
perry run -- --port 3000         # arguments for the program
```

The platform is `macos`, `ios`, `visionos`, `tvos`, `watchos`, `android`, `wearos`,
`linux`, `windows` or `web`. Without a file, Perry takes `entry` from `perry.toml`, then
`src/main.ts`, then `main.ts`. If several devices are connected, it asks.

| Flag | What it does |
|---|---|
| `--simulator <UDID>`, `--device <UDID>` | Apple simulator or device to use |
| `--local` | Compile on this computer, and fail if it lacks the tools |
| `--remote` | Compile on Perry's build server |
| `--no-open` | Do not open a browser for the web platform |
| `--type-check` | Check types with the project's own TypeScript before compiling |

Without `--local` or `--remote`, Perry uses the build server only for a phone, tablet,
watch or TV that this computer cannot build for. `perry run web` is described in
[Web](../platforms/web.md#perry-run-web).

## dev

Builds and starts the program, and does it again whenever a file changes.

```bash
perry dev src/main.ts
perry dev src/server.ts -- --port 3000       # arguments for the program
perry dev src/app.ts --watch shared/         # watch one more directory
```

Perry watches the project directory, which is the nearest one with a `package.json` or
`perry.toml`, for changes of `.ts`, `.tsx`, `.mts`, `.cts`, `.json` and `.toml` files. It leaves out
`node_modules`, `target`, `.git`, `dist`, `build`, `.perry-dev` and `.perry-cache`. If a build fails, it
waits for the next change. The builds are [debug builds](flags.md#debug-builds), and `-o` sets the
output (default: `.perry-dev/<name>`).

A `perry/ui` `State` with a number or a boolean that a widget reads keeps its value across a
restart. Other values start fresh. Perry finds a state by the order in which the program creates
them, so a new one can give later ones a wrong value; start `perry dev` again then.

[Environment variables](environment.md#perry-dev) lists more settings.

## target

Installs the libraries to build for another platform. A compile downloads them by itself
when they are missing, unless `PERRY_NO_AUTO_FETCH=1` is set.

```bash
perry target add android
perry target list
perry target remove android
```

`--ext`, `--ui` and `--wasm-host` choose the native extensions, the UI libraries or the
WebAssembly library of this computer instead. Without a network, use
`perry target add android --from <TGZ> --manifest <JSON>`.

## cache

```bash
perry cache info       # where the build cache is, and how big
perry cache clean      # delete it
```

See [Cache directory](cache-dir.md).

## check

Finds code that Perry cannot compile, without compiling it. It does not check types: use
`npx tsc --noEmit`, or compile with `--type-check`.

```bash
perry check src/
perry check src/ --fix
```

| Flag | What it does |
|---|---|
| `--check-deps` | Also check the packages in `node_modules` |
| `--strict` | Fail on warnings too |
| `--fix` | Fix the problems that Perry can fix safely |
| `--fix-dry-run` | Show the fixes without changing files |
| `--fix-unsafe` | Include fixes that Perry is less sure of |
| `--target harmonyos` | Also warn about calls that do nothing on HarmonyOS |

## doctor

Checks the linker, Perry's runtime library and the project configuration, and looks for
a new version.

```bash
perry doctor
```

`--quiet` shows only the checks that fail. `-v` adds details for people who work on Perry.
[Compatibility reports](telemetry.md) have two flags here: `--show-pending-reports` and
`--clear-report-cache`.

## explain

Explains an error code, with an example and a fix. Codes start with P (syntax), T
(types), U (not supported) or D (packages).

```bash
perry explain U001
```

## audit

Sends your source to Perry's scan service and shows the security problems it finds.

```bash
perry audit src/
perry audit src/ --fail-on B
```

| Flag | What it does |
|---|---|
| `--fail-on <GRADE>` | Lowest grade that passes: `A`, `B`, `C` or `D` (default: `D`) |
| `--severity <LEVEL>` | Lowest severity to report, such as `critical` or `high` (default: `all`) |
| `--ignore <RULES>` | Rules to leave out, as a comma-separated list |
| `--sbom` | List the Node APIs each package uses, from the last compile, and scan nothing |

`--sbom` works without the network. See
[Which APIs a package uses](security.md#sbom).

## verify

Sends a compiled program to Perry's service, which runs it and reports the result.

```bash
perry verify ./app
perry verify --attest ./app      # compare with ./app.attest.json, without the network
```

See [Attestation](security.md#emit-attest) for the second form.

## lock

Writes the hashes of the native libraries in `node_modules` to `perry.lock`, and fails if
one of them changes later.

```bash
perry lock                       # create or check perry.lock
perry lock --update <PKG>        # accept the new hash of a package
perry lock --frozen              # for CI: only check
```

## setup

Asks for the signing keys of a platform and saves them in `~/.perry/config.toml`.

```bash
perry setup ios
perry setup windows
```

The platforms are `ios`, `macos`, `visionos`, `tvos`, `watchos`, `android`, `harmonyos`
and `windows`. For Windows it downloads Microsoft's libraries (about 1.5 GB) instead, so
that you do not need Visual Studio; see [Windows](../platforms/windows.md).

| Flag | What it does |
|---|---|
| `--accept-license` | For `windows`, accept the Microsoft license without asking |
| `--development` | For `ios`, set up the connected device for development instead of the App Store |

## publish

Builds your app on Perry's build server, signs it, and uploads it to the store or
downloads it to `dist/`.

```bash
perry publish ios
perry publish macos --notarize
```

| Flag | What it does |
|---|---|
| `-o, --output <DIR>` | Directory for the finished app (default: `dist`) |
| `--project <DIR>` | Project directory |
| `--no-download` | Do not download the finished app |
| `--notarize` | Make a notarized DMG for macOS instead of uploading to the App Store |
| `--skip-audit` | Skip the security scan of the source |
| `--license-key <KEY>` | Perry Hub license key (or `PERRY_LICENSE_KEY`) |

Run `perry setup` first and you need no signing flags. `perry publish --help` lists them,
for Apple and Android. Flags for Apple are ignored for other platforms, with a message.
Windows apps are signed with the `[windows]` values of `perry.toml`. The first run creates
a free license key.

## appstore

Sets the "What's New" text for the App Store and Google Play.

```bash
perry appstore update-notes "Faster start" --locale en
perry appstore show-notes
perry appstore clear-notes
```

## login

Logs in to your Perry account with GitHub.

```bash
perry login
```

## updater

Signs updates for an app that updates itself with `@perry/updater`. See
[Update checks in your apps](../updater/overview.md).

```bash
perry updater keygen -o keys.json
perry updater sign -b ./app -v 1.2.0 -k keys.json
```

`perry updater verify` checks a signature. `sign-cli-manifest` and
`sign-target-manifest` are for releases of Perry itself.

## install

Installs npm packages with Bun or npm, scans them for malware, and runs no install
scripts unless you allow them.

```bash
perry install
perry install zod
perry install --run-scripts esbuild
```

| Flag | What it does |
|---|---|
| `-D, --save-dev` | Add to `devDependencies` |
| `--production` | Leave out `devDependencies` |
| `--installer bun\|npm` | Package manager to use (default: `bun` if installed) |
| `--run-scripts <PKG>` | Let a package run its install scripts |
| `--allow-risky <PKG>` | Accept a package that the scan rejects |

To allow scripts for good, list the packages in `package.json`:

```json
{
  "perry": {
    "allowScripts": ["esbuild", "@scope/native-addon"]
  }
}
```

Use the name in `node_modules`: for `"build-tool": "npm:esbuild@…"` that is
`build-tool`. It covers every installed version. Install scripts run with all your
rights, so allow few packages. Allowing scripts does not skip the scan, and `--skip-scan`
runs no scripts at all.

## types

Writes the type definitions of `perry/ui` and Perry's other modules to `.perry/types/`,
for your editor.

```bash
perry types
```

## i18n

Collects the texts of your app and adds them to `locales/*.json`. The languages come from
`[i18n]` in `perry.toml`.

```bash
perry i18n extract src/main.ts
```

See [Internationalization](../i18n/overview.md).

## native

For packages that make a Rust or C library usable from TypeScript.

```bash
perry native init my-lib --upstream-dep 'libfoo = "1.0"'
cd my-lib && perry native validate
perry native list                # the packages that come with Perry
```

`validate` builds the package and fails if a function that `package.json` declares does
not exist. `--no-build` checks the library as it is. See the
[Authoring guide](../native-libraries/authoring-guide.md).

## widget

Creates the Swift source of an iOS home-screen widget in `ios-widgets/`, and adds it to
`perry.toml`.

```bash
perry widget init WeatherWidget
```

See [Widgets](../widgets/overview.md).

## update

```bash
perry update                # install the newest version
perry update --check-only   # only look
perry update --mode auto    # save how to handle new versions from now on
```

The modes are `off`, `notify` (default), `prompt` and `auto`. See [Updates](updates.md).

## See also

- [Compiler Flags](flags.md)
- [Installation](../getting-started/installation.md)
