# CLI Commands

The default Perry build provides 22 top-level commands for compiling, checking,
running, publishing, security, package management, and project tooling.

## Command index

| Command | Purpose |
|---|---|
| `compile` (`build`) | Compile TypeScript to a native target. |
| `check` | Check Perry compatibility without producing a binary. |
| `init` | Initialize a Perry project. |
| `install` | Install npm dependencies behind Perry's malware-scan gate. |
| `doctor` | Diagnose the host toolchain and configuration. |
| `explain` | Explain a Perry diagnostic code. |
| `publish` | Build, sign, package, and publish an app. |
| `setup` | Configure platform credentials and SDK support. |
| `update` | Check for and install Perry updates. |
| `audit` | Scan source and emit security/SBOM information. |
| `verify` | Verify a binary or attestation. |
| `run` | Compile and run in one step. |
| `dev` | Watch, rebuild, and relaunch on changes. |
| `i18n` | Extract and manage application locales. |
| `login` | Authenticate a Perry account through GitHub OAuth. |
| `appstore` | Manage App Store release notes and metadata. |
| `types` | Generate TypeScript declarations for Perry built-ins. |
| `cache` | Inspect or clear Perry's on-disk cache. |
| `updater` | Generate keys and sign or verify updater payloads. |
| `native` | Scaffold, validate, and list native bindings. |
| `widget` | Scaffold and integrate home-screen widget targets. |
| `lock` | Create or verify the native-library supply-chain lockfile. |

The sections below cover the most common workflows. For every option and
feature-gated subcommand in the installed binary, use `perry <command> --help`.

See also: [perry.toml Reference](perry-toml.md) for project configuration.

## install

`perry install` delegates package resolution to Bun or npm with
`--ignore-scripts`, scans the installed packages, and runs lifecycle scripts
only after explicit approval. No package name or prefix is trusted by default,
including native-build dependencies such as `esbuild` and `sharp`.

Approve a dependency for one invocation:

```bash
perry install --run-scripts esbuild
```

Or record approval in the project's `package.json`:

```json
{
  "perry": {
    "allowScripts": ["esbuild", "@scope/native-addon"]
  }
}
```

Approvals use installed dependency names, including scopes and aliases, not
the package's self-declared `name`. They apply to every installed version with
that name, including nested dependencies. For an alias such as
`"build-tool": "npm:esbuild@..."`, approve `build-tool`, not `esbuild`.
Keep approvals narrow and review their sources and versions: approved scripts
run with your full privileges and inherited environment, without a sandbox.
Typosquatting checks inspect the declared package name, but `--allow-risky`
overrides select the installed name, just like script approvals.

Discovery follows the installed dependency graph, including symlinks into Bun
and pnpm stores and dependency links beside their physical packages. A cached
package's own store name does not independently grant script approval.
Multiple approved aliases to one physical package execute its
lifecycle scripts once per invocation; dependency-link cycles terminate.

`--run-scripts-all` explicitly approves every installed package. Neither form
of script approval bypasses the malware-scan gate. `--skip-scan` skips scanning
and leaves all lifecycle scripts disabled, even with script-approval flags.

## compile

Compile TypeScript to a native executable.

```bash
perry compile main.ts -o app
# Or shorthand (auto-detects compile):
perry main.ts -o app
```

| Flag | Description |
|------|-------------|
| `-o, --output <PATH>` | Output file path, or a directory for [`--target web`](flags.md#the-web-target) |
| `--target <TARGET>` | Platform target (see [Compiler Flags](flags.md)) |
| `--output-type <TYPE>` | `executable` (default), `dylib` (plugin), `cdylib` or `cstaticlib` ([C library](../language/c-libraries.md) of native files, shared or static) |
| `--print-hir` | Print HIR intermediate representation |
| `--emit-intents <PATH>` | Write the [`@tool`](../tools/overview.md) manifest to `PATH` |
| `--intents-format json\|markdown\|mcp\|swift` | Format of the `--emit-intents` manifest (default `json`) |
| `--no-link` | Produce object file(s) only, skip linking; written to `-o` (see [Compiler Flags](flags.md)) |
| `--keep-intermediates` | Keep `.o` and `.asm` files |
| `--enable-js-runtime` | Enable V8 JavaScript runtime fallback |
| `--enable-wasm-runtime` | Force-link the wasmi WebAssembly host runtime (auto-detected on `WebAssembly.*` use) |
| `--type-check` | Enable type checking via TypeScript |
| `--minify` | Minify and obfuscate output (`perry run web-legacy` enables it; no effect, with a warning, for `--target web`) |
| `--brotli` | With `--target web`, also write a Brotli copy of each page file ([details](flags.md#precompressed-output)) |
| `--wasi-preview <1\|2>` | With `--target wasi`, the WASI preview to build: `2` (default) is a WASI 0.2 component, `1` a preview 1 core module. `--target wasip1` is a deprecated spelling of `--target wasi --wasi-preview 1` and warns; a target or triple that contradicts the flag, and any other target, is an error |
| `--app-bundle-id <ID>` | Bundle ID (required for widget targets) |
| `--bundle-extensions <DIR>` | Bundle TypeScript extensions from directory |

```bash
# Basic compilation
perry compile app.ts -o app

# Cross-compile for iOS Simulator
perry compile app.ts -o app --target ios-simulator

# Build a plugin
perry compile plugin.ts --output-type dylib -o plugin.dylib

# Debug: view intermediate representation
perry compile app.ts --print-hir

# Build an iOS widget
perry compile widget.ts --target ios-widget --app-bundle-id com.myapp.widget
```

A compile that takes more than a second shows one line at the bottom of the
terminal, with the step, a percentage of the whole compile and the time so far:

```text
Compiling  [#############-----------]  58%  optimizing 9/15  1:12
```

The percentage appears once every file is read, and it stands still during the
whole-program analysis, whose length nobody knows before it ends: there the line
counts the steps of the analysis, which rise as long as it works. Warnings,
errors and the result are printed above the line, a repeated warning once, and
the line goes away at the end. `perry run` and `perry dev` show the same line
while they compile.

`-v` is the technical view, for a compile that is slow: one line per phase when
it ends, with its time, memory and LLVM units, and a line every 10 seconds while
a phase runs long. `-vv` prints every step.

With `TERM=dumb`, on Windows, or when stderr is not a terminal (CI, a pipe, a
file), Perry prints its steps as plain lines instead; `-q` shows no progress line
either. Set `PERRY_CODEGEN_PROGRESS=1` to get the plain lines of code generation
in a terminal. A warning of several places is printed once in every view, with
the number of further places.

After a compile of more than 30 seconds a line names [`--debug`](flags.md), which
builds much faster and gives a slower program.

## run

Compile and launch your app in one step.

```bash
perry run                          # Auto-detect entry file
perry run ios                      # Run on iOS device/simulator
perry run visionos                 # Run on Apple Vision Pro simulator/device
perry run android                  # Run on Android device
perry run web                      # Serve the web page and open it
perry run -- --port 3000           # Forward args to your program
```

| Argument / Flag | Description |
|------|-------------|
| `ios` | Target iOS (device or simulator) |
| `visionos` | Target visionOS (device or simulator) |
| `macos` | Target macOS (default on macOS host) |
| `web` | The page, served on `127.0.0.1` and opened in the browser ([details](flags.md#perry-run-web)) |
| `web-legacy` | The previous browser backend; opens its HTML file. Goes away in the next release |
| `--no-open` | With `web`: serve the page without opening a browser |
| `android` | Target Android device |
| `--simulator <UDID>` | Specify iOS simulator by UDID |
| `--device <UDID>` | Specify iOS physical device by UDID |
| `--local` | Force local compilation (no remote fallback) |
| `--remote` | Force remote build via Perry Hub |
| `--enable-js-runtime` | Enable V8 JavaScript runtime |
| `--enable-wasm-runtime` | Force-link the wasmi WebAssembly host runtime |
| `--type-check` | Enable type checking via TypeScript |
| `--` | Separator for program arguments |

**Entry file detection** (checked in order):
1. `perry.toml` → `[project] entry` field
2. `src/main.ts`
3. `main.ts`

**Device detection**: When targeting iOS, Perry auto-discovers available simulators (via `simctl`) and physical devices (via `devicectl`). For Android, it uses `adb`. When multiple targets are found, an interactive prompt lets you choose.

**Remote build fallback**: If cross-compilation toolchains aren't installed locally (e.g., Apple mobile targets on a machine without Xcode), `perry run ios` and `perry run visionos` can fall back to Perry Hub's build server when the backend supports the target. Use `--local` or `--remote` to force either path.

```bash
# Run a CLI program
perry run

# Run on a specific simulator
perry run ios --simulator 12345-ABCDE

# Force remote build
perry run ios --remote

# Serve the page and open it; Ctrl-C stops it
perry run web

# The previous browser backend, for one more release
perry run web-legacy
```

## dev

Watch your TypeScript source tree and auto-recompile + relaunch on every save.

```bash
perry dev src/main.ts                        # watch + rebuild + relaunch on save
perry dev src/server.ts -- --port 3000       # forward args to the child
perry dev src/app.ts --watch shared/         # watch an extra directory
perry dev src/app.ts -o build/dev-app        # override output path
```

| Flag | Description |
|------|-------------|
| `-o, --output <PATH>` | Output binary path (default: `.perry-dev/<entry-stem>`) |
| `--watch <DIR>` | Extra directories to watch (comma-separated or repeated) |
| `--` | Separator — everything after is forwarded to the compiled binary |

**How it works:**

1. Resolves the entry, computes the **project root** (walks up until it finds a `package.json` or `perry.toml`; falls back to the entry's parent directory).
2. Does an initial `perry compile`, then spawns the resulting binary with stdio inherited.
3. Watches the project root (plus any `--watch` dirs) recursively using the `notify` crate. A 300 ms **debounce** window collapses editor "save storms" into one rebuild.
4. On each relevant change: kill the running child, recompile, relaunch. A failed build leaves the old child dead and waits for the next change; no crash loop.

**Debug builds:** `perry dev` compiles like `perry compile --debug`: the fastest compile, unoptimized code. Set `PERRY_LL_OPT_LEVEL` (for example `s`, the normal level) to choose another level.

**What a rebuild reuses:** the session keeps every module's parsed, lowered and transformed form in memory, together with what that work read of the files and of the other modules. A rebuild takes a module over when all of that is unchanged, and prints its warnings again. When the compiler comes to hold more than a quarter of the memory (the machine's, or the limit of its control group), during a build or after it, it prints one line and drops the session. The build itself goes on, and later rebuilds collect every module. `PERRY_DEV_SESSION_MB=<n>` sets another limit. `PERRY_DEV_SESSION=0` turns this off, `PERRY_DEV_VERBOSE=1` prints how many module stages each rebuild took over, and `PERRY_DEV_VERIFY=1` compares every build with a full build and fails when they differ, or when what the session remembers of a module lacks something its work depends on.

**State across restarts:** `perry/ui` `State` values that hold a number or a boolean survive the restart. The child gets `PERRY_DEV_STATE=<output>.state` and rewrites that file on every `State.set`; the relaunched program reads it as its states are created. A state is matched by creation order and restored only when its kind (number or boolean) still matches. Strings, objects, arrays and closures start fresh, and adding or removing a `State` before others shifts the order, so later ones may take the wrong value or reset. Only a `State` that a widget reads goes through this path; one that no widget uses compiles to a plain local and starts fresh. A new `perry dev` session starts clean, and a program run without `perry dev` never reads or writes the file.

**What counts as a "relevant" change:**
- **Trigger extensions:** `.ts`, `.tsx`, `.mts`, `.cts`, `.json`, `.toml`
- **Ignored directories (not watched, never retrigger):** `node_modules`, `target`, `.git`, `dist`, `build`, `.perry-dev`, `.perry-cache`

**Benchmarks** (trivial single-file program, macOS):

| Phase | Time |
|---|---|
| Initial build (cold — runtime + stdlib rebuilt by auto-optimize) | ~15 s |
| Post-edit rebuild (hot libs cached on disk) | **~330 ms** |

The speedup on hot rebuilds comes from Perry's auto-optimize library cache and
the per-module object cache. In a multi-module project, unchanged modules reuse
cached object bytes while changed modules are parsed and compiled again. See
[Cache Directory](cache-dir.md) for placement, invalidation, and CI guidance.

**Not yet in scope (V2+):**
- Full HMR — "fast restart" is the honest target.

## check

Validate TypeScript for Perry compatibility without compiling.

```bash
perry check src/
```

| Flag | Description |
|------|-------------|
| `--check-deps` | Check `node_modules` for compatibility |
| `--deep-deps` | Scan all transitive dependencies |
| `--all` | Show all issues including hints |
| `--strict` | Treat warnings as errors |
| `--fix` | Automatically apply fixes |
| `--fix-dry-run` | Preview fixes without modifying files |
| `--fix-unsafe` | Include medium-confidence fixes |

```bash
# Check a single file
perry check src/index.ts

# Check with dependency analysis
perry check . --check-deps

# Auto-fix issues
perry check . --fix

# Preview fixes without applying
perry check . --fix-dry-run
```

## init

Create a new Perry project.

```bash
perry init my-project
cd my-project
```

| Flag | Description |
|------|-------------|
| `--name <NAME>` | Project name (defaults to directory name) |

Creates `perry.toml`, `package.json`, `src/main.ts`, `.gitignore`, and `tsconfig.json` (plus Perry type stubs under `.perry/types/`). The generated `package.json` carries the npm-interop layer, including an empty `perry.compilePackages` array — the sole config home for [compiling npm packages natively](../packages/porting.md).

## doctor

Check your Perry installation and environment.

```bash
perry doctor
```

| Flag | Description |
|------|-------------|
| `--quiet` | Only report failures |

Checks:
- Perry version
- System linker availability (cc/MSVC)
- Runtime library
- Project configuration
- Available updates

## explain

Get detailed explanations for error codes.

```bash
perry explain U001
```

Error code families:
- **P** — Parse errors
- **T** — Type errors
- **U** — Unsupported features
- **D** — Dependency issues

Each explanation includes the error description, example code, and suggested fix.

## publish

Build, sign, and distribute your app.

```bash
perry publish macos
perry publish ios
perry publish visionos
perry publish android
```

| Argument / Flag | Description |
|------|-------------|
| `macos` | Build for macOS (App Store/notarization) |
| `ios` | Build for iOS (App Store/TestFlight) |
| `visionos` | Build for visionOS |
| `android` | Build for Android (Google Play) |
| `linux` | Build for Linux (AppImage/deb/rpm) |
| `--server <URL>` | Build server (default: `https://hub.perryts.com`) |
| `--license-key <KEY>` | Perry Hub license key |
| `--project <PATH>` | Project directory |
| `-o, --output <PATH>` | Artifact output directory (default: `dist`) |
| `--no-download` | Skip artifact download |

Apple-specific flags (macOS, iOS, visionOS, tvOS and watchOS only):

| Flag | Description |
|------|-------------|
| `--apple-team-id <ID>` | Developer Team ID |
| `--apple-identity <NAME>` | Signing identity |
| `--apple-p8-key <PATH>` | App Store Connect .p8 key |
| `--apple-key-id <ID>` | App Store Connect API Key ID |
| `--apple-issuer-id <ID>` | App Store Connect Issuer ID |
| `--certificate <PATH>` | .p12 certificate bundle |
| `--provisioning-profile <PATH>` | .mobileprovision file (iOS) |

Android-specific flags:

| Flag | Description |
|------|-------------|
| `--android-keystore <PATH>` | .jks/.keystore file |
| `--android-keystore-password <PASS>` | Keystore password |
| `--android-key-alias <ALIAS>` | Key alias |
| `--android-key-password <PASS>` | Key password |
| `--google-play-key <PATH>` | Google Play service account JSON |

On first use, `publish` auto-registers a free license key.

Only the macOS, iOS, visionOS, tvOS and watchOS targets read, prompt for, export from the Keychain, upload or save Apple credentials. For every other target (Android, Linux, Windows, web) the `--apple-*`, `--certificate` and `--provisioning-profile` flags are ignored, and one line on stderr names the flags that were, never their values. Windows signing uses the `[windows]` Google Cloud KMS fields in `perry.toml`, not these flags.

`perry publish web` sends the same `web` target to the build hub as before; the hub's result follows the Perry version it runs. `web-runtime` and `wasm` mean `web`, with a warning. `perry publish web-legacy` is refused before consent or upload: the hub has no target by that name. Build it locally with `perry compile main.ts --target web-legacy -o app.html`.

## setup

Interactive credential wizard for app distribution, plus toolchain setup for Windows.

```bash
perry setup          # Show platform menu
perry setup macos    # macOS setup (signing credentials)
perry setup ios      # iOS setup (signing credentials)
perry setup visionos # visionOS setup (signing credentials)
perry setup android  # Android setup (signing credentials)
perry setup windows  # Windows toolchain (downloads MS CRT + Windows SDK via xwin)
```

`perry setup windows` downloads the Microsoft CRT + Windows SDK libraries (~1.5 GB) so Perry can link without Visual Studio Build Tools. Requires LLVM (`winget install LLVM.LLVM`) and prompts to accept the Microsoft redistributable license — pass `--accept-license` to skip the prompt for CI. Output lands at `%LOCALAPPDATA%\perry\windows-sdk`. See the [Windows platform guide](../platforms/windows.md) for the full toolchain comparison.

Credential wizards store their output in `~/.perry/config.toml`.

## update

Check for and install Perry updates.

```bash
perry update                # Update to latest
perry update --check-only   # Check without installing
perry update --force        # Ignore the cached answer
perry update --mode auto    # Save how updates should behave, then exit
```

`perry update` installs whatever the release infrastructure offers, whichever
source the background check uses, and verifies its signature before replacing
anything.

`--mode` writes `[update] mode` to `~/.perry/config.toml`:

| mode | behaviour |
|---|---|
| `off` | Never check, never say anything. |
| `notify` | Mention a newer version at the end of a run. The default. |
| `prompt` | Mention it, then ask. |
| `auto` | Install at the end of a successful run. |

`perry update` itself ignores the mode — asking for it explicitly is the point.
`prompt` and `auto` refuse to install when the command failed, when a package
manager owns this Perry, or when the install directory is not writable, and say
which.

Full reference, including where the check asks and the release cooldown:
[Updates](updates.md).

## i18n

Internationalization tools for managing locale files and extracting localizable strings.

### `perry i18n extract`

Scan source files and generate/update locale JSON scaffolds:

```bash
perry i18n extract src/main.ts
```

Detects string literals in UI component calls (`Button`, `Text`, `Label`, etc.) and `t()` calls. Creates `locales/*.json` files based on the `[i18n]` config in `perry.toml`.

See the [i18n documentation](../i18n/overview.md) for full details.

## native

Tooling for native-bindings packages — Rust crates exporting `extern "C"` symbols that Perry's compiler links into your TypeScript program. See [Native Bindings — Overview](../native-libraries/overview.md) for the architecture this fits into.

### `perry native init <name>`

Scaffold a new native-bindings package:

```bash
perry native init my-bindings \
  --description "Native bindings for libfoo" \
  --upstream-dep 'libfoo = "1.0"' \
  --github-owner my-handle
```

Creates a directory with:

- `package.json` (`perry.nativeLibrary` block: `abiVersion` + `functions[]` + per-target build config)
- `Cargo.toml` (depends on `perry-ffi` through the Perry repository because the
  crate is not currently available from crates.io; pin a tested tag or commit
  before releasing your wrapper)
- `src/lib.rs` (one example `#[unsafe(no_mangle)] pub extern "C" fn js_<name>_hello`)
- `src/index.ts` (TypeScript surface user code imports)
- `README.md`, `LICENSE`, `.gitignore`
- `.github/workflows/release.yml` — multi-target prebuild matrix (x86_64 + aarch64 macOS / Linux + Windows) on tag, attaches staticlibs to the GitHub release

Pass `--force` to overwrite an existing directory.

See the [Authoring Guide](../native-libraries/authoring-guide.md) for the full walkthrough.

### `perry native validate`

Run from a wrapper's root:

```bash
cd my-bindings
perry native validate
```

Parses `package.json`, runs `cargo build --release`, locates the resulting `.a` / `.lib` / `.dylib`, walks `nm -gP` over its symbols, and diffs against the manifest's `functions[].name` array. Reports:

- ❌ **declared functions with no matching symbol** — broken bindings (typo in `name` field, missing `#[unsafe(no_mangle)]`, etc.); exits 1.
- ⚠ **`js_*` symbols not in the manifest** — unreachable from user code (forgot to declare them, or named something internal `js_*` accidentally).

Pass `--no-build` to skip the `cargo build` step when you're iterating on the manifest only.

### `perry native list`

Enumerates the well-known bindings shipped with this Perry build:

```bash
perry native list
```

Output:

```text
29 bindings ship with this Perry build:

  argon2                        → perry-ext-argon2                  (#466)
  bcrypt                        → perry-ext-bcrypt                  (#466)
  better-sqlite3                → perry-ext-better-sqlite3          (#466)
  …
```

Pass `--format json` for machine-readable output. Resolution order printed at the bottom — bindings discovered via `node_modules/<pkg>/package.json` `perry.nativeLibrary` always win over the well-known set.

## Next Steps

- [Compiler Flags](flags.md) — Complete flag reference
- [Getting Started](../getting-started/installation.md) — Installation
