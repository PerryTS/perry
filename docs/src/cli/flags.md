# Compiler Flags

The flags of `perry compile`, in the same groups and words as
`perry compile --help`. `perry compile -h` shows only the common ones.

```bash
perry compile main.ts -o app
perry main.ts -o app            # the same, shorter
```

## Common flags

| Flag | What it does |
|---|---|
| `-o, --output <PATH>` | Where to write the program; a directory for `--target web`. |
| `--target <TARGET>` | Platform to build for (default: this computer). See [Targets](#targets). |
| `--debug` | Build faster, for a slower program. See [Debug builds](#debug-builds). |
| `--debug-symbols` | Keep function names and line numbers for debuggers and crash reports. See [Source-level debugging](debugging.md). |
| `--type-check` | Check types with the project's own TypeScript before compiling. See [Type checking](../language/type-system.md#type-checking-with---type-check). |
| `--embed <PATTERN>` | Put a file, directory or glob pattern inside the program (repeatable). See [Embedding files](embedding.md). |
| `--no-cache` | Compile everything again instead of reusing earlier results. |

## Global options

Every command takes these.

| Flag | What it does |
|---|---|
| `-v, --verbose` | Show more details, such as the time of each compile phase (`-vv`: every step). See [compile](commands.md#compile). |
| `-q, --quiet` | Show only errors. |
| `--format text\|json` | Format of the output (default: `text`). |
| `--no-color` | Do not use colors. |

## Targets

| `--target` | Builds for |
|---|---|
| *(none)* | This computer |
| `macos` | [macOS](../platforms/macos.md) |
| `windows`, `windows-x86_64`, `windows-aarch64` | [Windows](../platforms/windows.md); `windows` alone is x86-64 unless you build on an ARM64 PC |
| `windows-winui` | Windows with [WinUI 3 controls](../platforms/windows.md#winui-3-fluent-target) |
| `linux`, `linux-x86_64`, `linux-aarch64` | [Linux](../platforms/linux.md) with glibc |
| `linux-musl`, `linux-aarch64-musl` | Linux, as a fully static program without a user interface |
| `ios`, `ios-simulator` | [iPhone and iPad](../platforms/ios.md) |
| `visionos`, `visionos-simulator` | [Apple Vision Pro](../platforms/visionos.md) |
| `tvos`, `tvos-simulator` | [Apple TV](../platforms/tvos.md) |
| `watchos`, `watchos-simulator` | [Apple Watch](../platforms/watchos.md) |
| `android`, `android-x86_64` | [Android](../platforms/android.md) on ARM64 or x86-64 |
| `wearos` | [Wear OS](../platforms/wearos.md) |
| `harmonyos`, `harmonyos-simulator` | [HarmonyOS NEXT](../platforms/harmonyos.md) |
| `web` | [A web page](../platforms/web.md) |
| `wasi` | A WASI 0.2 component; with `--wasi-preview 1`, a preview 1 module |
| `ios-widget`, `ios-widget-simulator`, `watchos-widget`, `watchos-widget-simulator`, `android-widget`, `wearos-tile` | [Home-screen widgets](../widgets/overview.md) |

Older names still work and print a warning: `web-runtime` and `wasm` mean `web`,
and `wasip1` means `wasi` with `--wasi-preview 1`. `web-legacy` is the previous
web backend and goes away in the next release.

## Target

| Flag | What it does |
|---|---|
| `--platform node\|bun` | Runtime whose global APIs the program sees (default: `node`). See [Bun programs](bun-platform.md). |
| `--libc glibc\|musl` | C library for Linux: `glibc` (default) or `musl`, which makes a fully static program. |
| `--march <CPU>` | Oldest processor the program must run on. See [Processors](#processors). |
| `--wasi-preview 1\|2` | WASI version for `--target wasi`: `2` (default) or `1`. |
| `--brotli` | Also write a Brotli copy of each file of a `--target web` page. See [Compressed copies](../platforms/web.md#compressed-copies). |
| `--minify` | Shorten names and whitespace in the output of `--target web-legacy`. |
| `--app-bundle-id <ID>` | Bundle identifier of the app, required for widget targets. |
| `--skip-swift-build` | Write the Swift source of an Apple widget without building it. |
| `--min-windows-version 7\|8\|10` | Oldest Windows version the program must run on (default: `10`). See [Windows 7](../platforms/windows-7.md). |
| `--windows-subsystem auto\|console\|windows` | Whether a Windows program opens a console (default: `auto`: not for a program that uses `perry/ui`). |
| `--p12-keystore <FILE>` | Keystore that signs a [HarmonyOS](../platforms/harmonyos.md) app (`.p12`). |
| `--p12-password <PASSWORD>` | Password of the HarmonyOS keystore. |
| `--harmonyos-cert <FILE>` | Certificate chain of a HarmonyOS app (`.cer` or `.pem`). |
| `--harmonyos-profile <FILE>` | Provisioning profile of a HarmonyOS app (`.p7b`). |
| `--harmonyos-key-alias <NAME>` | Name of the key in the HarmonyOS keystore (default: `debugKey`). |

`perry setup harmonyos` saves the signing values, so that you do not have to pass
them, the password included, on the command line.

## Source and modules

| Flag | What it does |
|---|---|
| `--define <NAME=EXPR>` | Replace a global name in the source with an expression (repeatable). See [Build-time values](build-values.md). |
| `--features <NAMES>` | Set `__feature_NAME__` to `1` for each name in a comma-separated list. |
| `--module-alias <SPECIFIER=FILE>` | Use a file of your choice for a module (repeatable). See [Replacing a module](build-values.md#replacing-a-module). |
| `--source-root <DIR>` | Make source paths in the program relative to this directory. See [Source paths](build-values.md#source-paths). |
| `--source-root-target <PATH>` | Path the program shows for `--source-root`, or `@entry` for its own directory (default: `/`). |
| `--no-codegen` | Skip the `perry.codegen` commands of `package.json`. See [Project configuration](../getting-started/project-config.md). |
| `--bundle-extensions <DIR>` | Compile the extensions found in this directory into the program. See [Native extensions](../plugins/native-extensions.md). |
| `--enable-wasm-runtime` | Include WebAssembly support even if the source never names `WebAssembly`. |

## Output

| Flag | What it does |
|---|---|
| `--output-type <TYPE>` | What to build (default: `executable`). See [Output types](#output-types). |
| `--no-link` | Write object files and do not link them. |
| `--keep-intermediates` | Keep the object files after linking. |
| `--cache-dir <DIR>` | Directory for the build cache (default: `node_modules/.cache/perry`). See [Cache directory](cache-dir.md). |
| `--emit-intents <PATH>` | Write a list of the program's `@tool` methods to this file. See [Tools](../tools/overview.md). |
| `--intents-format json\|markdown\|mcp\|swift` | Format of the `--emit-intents` file (default: `json`). |
| `--unloadable-image` | Let the host program unload a `staticlib` while it runs. |

### Output types

| `--output-type` | Builds |
|---|---|
| `executable` | A program (default) |
| `dylib` | A shared library for a [plugin](../plugins/overview.md) |
| `staticlib` | A static library to link into a [native host program](native-hosts.md) |
| `cdylib`, `cstaticlib` | A shared or static [C library](../language/c-libraries.md) made of `"use native"` files |

## Speed and size

| Flag | What it does |
|---|---|
| `--fast-math` | Allow faster arithmetic whose last digits can differ from Node. See [Fast-math](fast-math.md). |
| `--fp-contract off\|on\|fast` | Join a multiply and an add into one step (default: `off`, or `fast` with `--fast-math`). |
| `--function-source full\|header` | How much source text `Function.toString()` keeps (default: `full`); `header` keeps the name and parameters. |
| `--record-function-order` | Build a program that records which functions run first. See [Function order](function-order.md). |
| `--function-order <FILE>` | Place the functions of a recording together, for a faster start. |
| `--report-size` | Write a report of what takes space in the program, to `<output>.size-report.md`. |
| `--facts production\|off\|dev` | Whether to analyze the whole program to make it faster (default: `production`). See [Whole-program analysis](whole-program-analysis.md). |
| `--facts-budget <UNITS>` | Work limit of the whole-program analysis, in units (default: `unlimited`). |
| `--facts-memory <GB>` | Memory limit of the whole-program analysis, in GB or `unlimited` (default: half the memory). |

## Checks and security

| Flag | What it does |
|---|---|
| `--lockdown` | Refuse a program that can start other programs or load native libraries. See [Lockdown](lockdown.md). |
| `--strict-dynamic-import` | Fail if a dynamic `import()` names a module only at run time. |
| `--strict-unimplemented` | Fail if the source uses a Node API that Perry does not have. |
| `--allow-computed-proto-writes` | Let `obj[key] = value` change the prototype when `key` is `"__proto__"`. |
| `--allow-computed-builtin-writes` | Let `obj[key] = value` replace a built-in function. See [Replacing built-in functions](../language/limitations.md#replacing-built-in-functions). |
| `--native-debug` | Check the memory of `"use native"` files while the program runs (macOS and Linux). See [Native files](../language/native-files.md). |
| `--native-sanitize thread\|address` | Build `"use native"` files with an LLVM sanitizer (macOS and Linux). See [Sanitizers](../language/native-files.md#sanitizers). |
| `--emit-attest` | Write a file with the program's hash, for `perry verify --attest`. See [Attestation](emit-attest.md). |
| `--emit-sandbox` | Write a macOS sandbox profile for the program. See [Sandbox profiles](emit-sandbox.md). |

To refuse `eval` and `new Function` with a text known only at run time, set
`perry.eval = "error"`. See [Refusing code run from text](../language/limitations.md#refusing-eval).

Without the two `--strict` flags the program builds, and throws an error only
if it reaches such a line.

## Embedding files

| Flag | What it does |
|---|---|
| `--sea` | Make the embedded files available through `node:sea`. See [node:sea](embedding.md#nodesea). |
| `--asset-module <SPECIFIER=DIR>` | Create a module that lists the files of a directory (repeatable). See [Asset modules](embedding.md#asset-modules). |
| `--bunfs-root <DIR>` | Directory that holds the files a Bun program reads from `/$bunfs/root/`. See [Files of a Bun program](embedding.md#files-of-a-bun-program). |

## UI testing

| Flag | What it does |
|---|---|
| `--enable-geisterhand` | Include a server that lets tests control the user interface. See [Geisterhand](../testing/geisterhand.md). |
| `--geisterhand-port <PORT>` | Port of the test server, which this flag also turns on (default: `7676`). |

## Debugging the compiler

For people who work on Perry, or who look for the reason of a slow or wrong
program. [Compiler diagnostics](compiler-diagnostics.md) explains them.

| Flag | What it does |
|---|---|
| `--print-hir` | Print the compiler's internal form of the program. |
| `--trace <STAGES>` | Write out compiler stages: `hir`, `llvm` or `all`, as a comma-separated list. |
| `--focus <NAME>` | Limit `--trace hir` to functions and classes whose name contains this text. |
| `--opt-report[=json]` | Report the values whose type Perry could not prove, and why. |
| `--emit-types <DIR>` | Write the source with the types Perry proved to this directory. |
| `--explain-lowering` | Report how values are stored in the compiled code. |
| `--verify-native-regions` | Check how the compiler stores values, and compile everything again. |
| `--disable-buffer-fast-path` | Turn off the fast reads and writes of `Buffer` and `Uint8Array`. |
| `--typed-feedback-sites <FILE>` | Write the list of places that a run with type feedback records. |
| `--typed-feedback-profile <FILE>` | Use the types recorded by an earlier run. |
| `--statepoint-report[=json]` | Report the calls at which the garbage collector must find live values. |
| `--facts-stop-at <N>` | With `--facts dev`, stop at this unknown value (default: `1`). |
| `--facts-list-unknown` | With `--facts dev`, list every unknown value instead of stopping. |

## Flags the help does not show

They work, but few people need them.

| Flag | What it does |
|---|---|
| `--host-surface`, `--native-…` | For libraries that a native host program links. See [Native host programs](native-hosts.md). |
| `--print-api-manifest[=json\|markdown\|dts]` | Print the list of Node and Perry APIs that this version supports. Works without a command. |
| `--no-auto-optimize`, `--minimal-stdlib` | Turn off the small runtime of [very small programs](../runtime/tiny-programs.md). |

## Debug builds

`--debug` skips the optimizer. The program does the same, slower.
`debug = true` in the [`[build]`](perry-toml.md#build) section of `perry.toml`,
or `PERRY_DEBUG_BUILD=1`, does the same as the flag. `perry dev` always builds
this way.

- On Linux the build uses `ld.lld` if version 13 or newer is installed.
  `PERRY_LINK_LLD=off` keeps the system linker.
- For a very large program the whole-program analysis stops at a fixed limit.
  `--facts` and `--facts-budget` change that.
- `--debug` keeps no symbols. Add `--debug-symbols` for a debugger.

## Processors

A program runs on any processor from the default on, whatever computer built it:

| Platform | Default |
|---|---|
| x86-64 Linux, macOS and Windows | `x86-64-v3` (with AVX2) |
| Apple silicon macOS | `apple-m1` |
| ARM64 Linux | `armv8-a` |

`--march` takes another LLVM processor name, such as `x86-64-v2`, `znver4` or
`apple-m2`. `native` uses all of this computer's instructions: the program then
fails on a processor that lacks one of them. `generic` is the oldest processor of
the platform. `march` in the [`[build]`](perry-toml.md#build) section of
`perry.toml` and `PERRY_TARGET_CPU` do the same. The flag changes your code, not
Perry's runtime.

## Environment variables

| Variable | What it does |
|---|---|
| `PERRY_NO_CACHE=1` | The same as `--no-cache`. |
| `PERRY_CACHE_DIR` | The same as `--cache-dir`. |
| `PERRY_TARGET_CPU` | The same as `--march`. |
| `PERRY_DEBUG_BUILD=1` | The same as `--debug`. |
| `PERRY_CODEGEN_MEMORY_MB` | Memory in megabytes that the compiler tries to stay within (default: from the free memory). |
| `PERRY_FACTS_MODE`, `PERRY_FACTS_MAX_WORK`, `PERRY_FACTS_MAX_MEMORY` | The same as `--facts`, `--facts-budget` and `--facts-memory`; `0` means unlimited. |
| `PERRY_LICENSE_KEY` | License key for `perry publish`. |
| `PERRY_APPLE_CERTIFICATE_PASSWORD` | Password of the `.p12` certificate for `perry publish`. |
| `PERRY_NO_UPDATE_CHECK=1` | Never look for a new version. See [Updates](updates.md). |

A flag wins over its variable, and the variable wins over `perry.toml` and
`package.json`.

## See also

- [Commands](commands.md)
- [perry.toml reference](perry-toml.md)
- [Platforms](../platforms/overview.md)
