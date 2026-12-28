# Compiler Flags

Reference for the public `perry compile` flags plus Perry's global flags. The
installed binary remains authoritative for feature-gated commands; use
`perry --help` and `perry <command> --help` to inspect that exact build.

## Build-location independent paths

`--source-root <DIR>` (or `PERRY_SOURCE_ROOT=<DIR>`) bakes module source paths
relative to `<DIR>` instead of the directory the program was built in. A module
at `<DIR>/a/b.js` sees `/a/b.js` in `__dirname`, `__filename` and
`import.meta.{url,dirname,filename,resolve}`, as the base of `require` /
`createRequire`, in `require.cache` keys, `require.resolve` results, stack-frame
labels and the text of runtime error messages. `--source-root-target <PATH>`
(or `PERRY_SOURCE_ROOT_TARGET`) replaces the default `/` with another absolute
path, so `--source-root /build/app --source-root-target /srv/app` bakes
`/srv/app/a/b.js`.

```sh
perry compile src/index.js --source-root "$PWD" -o app
```

Compile-time file access, diagnostics and `--debug-symbols` are unchanged;
only values the program can observe are rebased. A module outside `<DIR>`
(a linked package, say) keeps its real path and the compiler warns once per
such module. Without the option the output is byte-identical to before. Both
build and object caches include the effective root and target.

## Build-time defines

`--define NAME=EXPR` is repeatable. It replaces unbound identifier reads and
dotted names before lowering, including `typeof` guards, object shorthand,
and worker paths. Local variables and parameters with the same name retain
their normal meaning. Values are JSON expressions or identifier expressions;
quote a JavaScript string inside the shell argument:

```sh
perry compile src/index.ts --define 'OPENCODE_VERSION="1.18.30"' \
  --define 'process.env.OPENTUI_LIBC="glibc"'
```

The nearest `perry.json` above the entry can hold the same expressions:

```json
{
  "define": {
    "OPENCODE_VERSION": "\"1.18.30\"",
    "OPENCODE_CHANNEL": "\"latest\"",
    "OPENCODE_MODELS_DEV": "{\"provider\":{\"models\":{}}}"
  }
}
```

A CommonJS `require('./x')` that only a dead branch reaches is not compiled in:
`--define process.env.FLAG=undefined` drops the files behind
`if (process.env.FLAG)`. Only defines and the target's `process.platform`
decide; a variable no define sets keeps both branches. A module that uses
`require` other than as `require('<literal>')` keeps every file.

Strings in `perry.json` are JavaScript expressions, as in Bun's `define` map.
Existing `package.json` `perry.define` strings keep their literal-string
meaning. Precedence is package literals, then `perry.json`, then CLI flags;
the last CLI value wins. Both build and object caches include the effective map.

Large JSON-compatible literals (including defines) can stay serialized in the
executable and use the built-in JSON parser when evaluated. Two thresholds
control this, independently of generated function instruction budgets:

- Flat arrays of numbers, strings, booleans and null use this path at 1,024
  value nodes or 64 KiB of string data.
- All other JSON-compatible object/array literals use it at 24,576 value nodes
  or 1 MiB of key/string data, to avoid excessive LLVM code generation.

Nodes include the root and nested values; bytes count UTF-8 key/string content,
excluding whitespace. Mid-size records keep ordinary lowering and its static
property layouts for fast reads. Each evaluation still creates a fresh value,
and `typeof` guards fold before lowering. Literals with JavaScript-specific
behavior, such as a `__proto__` setter, keep ordinary expression lowering.

`import.meta.resolve(specifier[, parent])` returns a `file://` URL for filesystem
targets and a `node:` specifier for supported builtins. Literal
module and asset specifiers resolve at compile time; dynamic specifiers resolve
from the calling module or an explicit directory/file URL at runtime, including
packages installed in that directory's `node_modules` after compilation.
Resolution does not execute the target module. Missing runtime targets throw
an error with code `ERR_MODULE_NOT_FOUND`. Static URLs refer to the resolved
files; deploy those files when the application reads their contents.

For OpenCode v1.18.30, after installing its dependencies, run:

```sh
MODELS_DEV_API_JSON=/path/to/models-snapshot.json \
  bun scripts/build_opencode.ts /path/to/opencode --perry /path/to/perry \
  --output ./opencode-native
```

The harness merges release defines into `packages/opencode/perry.json`, reads
the version from OpenCode's package, uses channel `latest`, imports upstream
`script/generate.ts` for the models snapshot, and supplies native worker source
entries. Use `--os linux --libc glibc` (or `musl`) for the eight Linux defines;
`--prepare-only` writes the configuration without compiling. Other OpenCode
compatibility requirements are tracked separately in issue #10107.

## Global Flags

Available on all commands:

| Flag | Description |
|------|-------------|
| `--format text\|json` | Output format (default: `text`) |
| `-v, --verbose` | Show more (repeatable: `-v`, `-vv`, `-vvv`). In a terminal a compile shows one [progress line](commands.md#compile), warnings, errors and the result; `-v` shows one line per phase with its time, memory and units instead, and `-vv` every step |
| `-q, --quiet` | Suppress non-error output |
| `--no-color` | Disable ANSI color codes |

Successful compilation keeps Cargo, clang, Swift, and linker implementation
details out of the default output. Pass `-v` to print those toolchain
diagnostics, a repeated linker warning once, or `-vv` to stream them all; if an internal tool fails, Perry shows its captured output even
without `--verbose`.

## Compilation Targets

Use `--target` to cross-compile:

| Target | Platform | Notes |
|--------|----------|-------|
| *(none)* | Current platform | Default behavior |
| `ios-simulator` | iOS Simulator | ARM64 simulator binary |
| `ios` | iOS Device | ARM64 device binary |
| `visionos-simulator` | visionOS Simulator | Apple Vision Pro simulator build |
| `visionos` | visionOS Device | Apple Vision Pro device build |
| `macos` | macOS | Native macOS app bundle/build |
| `tvos` | tvOS Device | ARM64 Apple TV app |
| `tvos-simulator` | tvOS Simulator | Apple TV simulator app |
| `watchos` | watchOS Device | Apple Watch app |
| `watchos-simulator` | watchOS Simulator | Apple Watch simulator app |
| `android` | Android | ARM64 device build |
| `android-x86_64` | Android | x86_64 emulator/device build |
| `ios-widget` | iOS Widget | WidgetKit extension (requires `--app-bundle-id`) |
| `ios-widget-simulator` | iOS Widget (Sim) | Widget for simulator |
| `watchos-widget` | watchOS Complication | WidgetKit extension for Apple Watch |
| `watchos-widget-simulator` | watchOS Widget (Sim) | Widget for watchOS simulator |
| `android-widget` | Android Widget | Android App Widget (AppWidgetProvider) |
| `wearos-tile` | Wear OS Tile | Wear OS Tile (TileService) |
| `wearos` | Wear OS App | ARM64 Wear OS application shared library |
| `harmonyos` | HarmonyOS NEXT | ARM64 OHOS HAP/native library |
| `harmonyos-simulator` | HarmonyOS Simulator | x86_64 OHOS simulator output |
| `web` | Browser | A page directory (`index.html`, `perry-host.js` and the module) that runs a Preview 1 module with Perry's Rust runtime; see [the web target](#the-web-target) |
| `web-runtime`, `wasm` | Browser | Older names of `web`: still accepted, with a warning on stderr |
| `web-legacy` | Browser (previous backend) | One HTML file with embedded WASM, or a raw `.wasm` with `-o x.wasm`. Prints a deprecation warning and goes away in the next release |
| `windows` | Windows | Win32/GDI executable for the native Windows host architecture; x64 when cross-compiling from another OS |
| `windows-x86_64` | Windows x64 | Explicit x64 MSVC target |
| `windows-aarch64` | Windows ARM64 | Explicit ARM64 MSVC target (`windows-arm64` is accepted as an alias) |
| `windows-winui` | Windows (Fluent) | Opt-in WinUI 3 / Fluent backend for core Perry controls. Requires the Windows App SDK 2.0 runtime; see [Windows](../platforms/windows.md#winui-3-fluent-target). |
| `linux` | Linux | GTK4 executable |
| `linux-x86_64` | Linux x64 (glibc) | Explicit x86_64 GNU target |
| `linux-aarch64` (`linux-arm64`) | Linux arm64 (glibc) | Explicit aarch64 GNU target |
| `linux-musl` (`linux-x86_64-musl`) | Linux x64 (musl) | Fully static headless/server target |
| `linux-aarch64-musl` | Linux arm64 (musl) | Fully static headless/server target |

## The web target

```bash
perry compile app.ts --target web -o dist/
python3 -m http.server 8000 --directory dist --bind 127.0.0.1
```

Open `http://127.0.0.1:8000/` in Chrome or Edge 137, Firefox 153 or Safari 27 or
later: the page needs WebAssembly JavaScript Promise Integration (JSPI). An older
browser, Safari 26 and iOS 26 included, shows a message naming these versions and runs
nothing. Serve the files over HTTP rather than opening a file URL.

> **Breaking change.** `--target web` used to write one HTML file (`-o app` gave
> `app.html`). It now writes the directory described here, so `-o` names a directory:
> `-o app.html` and `-o app.wasm` are refused with a message that names the directory
> form, and an existing file at the `-o` path is never replaced. `--minify` has no effect
> on a page and says so. `--target web-legacy` keeps the old output for one more release.

The output directory (default: `dist`) contains `index.html`, `perry-host.js` and
`app.wasm`; `--brotli` adds a [precompressed `.br` copy](#precompressed-output)
of each. The module name follows the input filename. Use a separate directory per application:
the compiler refuses to replace modified HTML or JavaScript.
Rebuilding an unchanged module needs no replacement. For a changed module,
Perry uses atomic file exchange on supported macOS and Linux filesystems.
If safe exchange is unavailable, choose a new output directory with `-o`;
Perry leaves the existing module in place. New files require a filesystem
that can publish a staged file without overwriting an existing name. Perry
never streams a partial module into the served path. If an exchange displaces
a concurrent edit, check the diagnostic for the active module and backup path
before restoring the edit.

This target needs a compiler built with `target-wasi` and the same runtime and
linker as `--target wasi --wasi-preview 1`. The page displays standard output and errors as
text. For a terminal check, run `node dist/perry-host.js` with Node 26.
The host provides clocks, timers and randomness, not a filesystem or sockets.
For a browser UI, try `perry compile docs/examples/ui/counter.ts --target web -o counter/`.
The [DOM UI](../ui/web-dom.md) builds most of `perry/ui` and lists the calls it
does not implement, which fail to link. UI pages require a browser. Library output and
`--no-link` are not supported for pages.

Programs that can queue work keep the normal WASI startup and exit sequence
unless an embedding adapter requests control with `js_set_event_loop_host_driven(1)`
before the entry point returns. After that handoff, the host waits for each
`perry_web_loop_turn` to finish and schedules the next turn using the delay
returned by the Rust runtime. A negative delay means idle. If the adapter
is no longer in control when a wait ends, the pending wake does not run another turn.
Programs proven synchronous omit these exports. Use a matching Preview 1
runtime archive.

### perry run web

```bash
perry run web app.ts          # compile, serve, open the browser
perry run web app.ts --no-open
perry --format json run web app.ts
```

`perry run web` compiles the page into a scratch directory, serves it on
`127.0.0.1` at a free port, prints the URL and runs until Ctrl-C, which stops the
server and removes the directory (on Windows, Ctrl-C leaves the directory under the
system temp directory). The server answers GET and HEAD only, serves files below
that directory only (a path with `..`, an encoded `..`, and on Windows a backslash or a drive letter
are refused, and so is a symlink that leads out), and checks that the `Host` header
names the loopback address and port. `.wasm` is served as `application/wasm`, so the
page compiles its module while it downloads. A program that fetches a relative URL
gets the files of the page directory, as on a static host; to ship other assets, build
with `perry compile main.ts --target web -o dist/` and host `dist/` yourself.

A browser is opened unless `--no-open` is given, `--format json` is used, `CI` is set,
or a Linux session has neither `DISPLAY` nor `WAYLAND_DISPLAY`. With `--format json`
the command prints the compile record, then one line
`{"target":"web","url":"http://127.0.0.1:PORT/","directory":"..."}` and keeps
serving; a script reads that line, drives the URL, then sends SIGINT. `--remote` is
refused: the page is always built locally. Arguments after `--` are refused too: a page has no command line.

### Precompressed output

`--brotli` also writes `index.html.br`, `perry-host.js.br` and `app.wasm.br`
(Brotli quality 11, 16 MB window). Use it for a deploy build on a host that serves
precompressed files; leave it off while developing, because quality 11 is slow.
On `docs/examples/ui/counter.ts`, `app.wasm` is 4.0 MB, 1.5 MB with `gzip -9`
and 1.1 MB as `.br`, and the flag adds about 5 s of CPU time to the build. A
module that links every engine is 12.7 MB, 3.5 MB as `.br`, and adds about 20 s.
The flag is an error for any other `--target`.

A `.br` file never outlives or differs from the file it copies. A build that
reaches publication deletes the old `.br` files first, whether or not it passes
`--brotli`, and writes new ones only after it has published. A build that fails
before publication, such as a compile error, leaves the plain files and their
`.br` copies as they were. If you edit a file after the build, recompress it or
delete its `.br` copy.

A static host must send the `.br` file only to a request that accepts Brotli: its
`Accept-Encoding` lists `br` with a quality other than `0` (`br;q=0` refuses it).
Any other request gets the plain file. Both responses carry
`Vary: Accept-Encoding`, so a cache keeps them apart. The compressed one also
carries `Content-Encoding: br`. Its `Content-Type` is that of the plain file:

| Requested file | `Content-Type` |
|----------------|----------------|
| `app.wasm` | `application/wasm` |
| `perry-host.js` | `text/javascript` |
| `index.html` | `text/html; charset=utf-8` |

A browser refuses to stream-compile a module sent as anything but `application/wasm`.

## Output Types

Use `--output-type` to change what's produced:

| Type | Description |
|------|-------------|
| `executable` | Standalone binary (default) |
| `dylib` | Shared library (`.dylib`/`.so`) for [plugins](../plugins/overview.md) |
| `staticlib` | Static archive (`.a`/`.lib`) exposing `perry_module_init` for a native host |
| `cdylib` | Shared C library (`lib<name>.dylib`/`lib<name>.so`) made of [native files](../language/native-files.md) only, without Perry's runtime |
| `cstaticlib` | The same C library as a static archive (`lib<name>.a`) with the same header; a program that links it needs only the C library |

Any other value is an error that lists these five.

A `cdylib` or `cstaticlib` exports the functions that its entry file exports, under the names they have there, and nothing else; every file of the program must start with `"use native"`. It is for macOS and Linux. Beside the library Perry writes `<name>.h`, a header for C and C++ with the classes these functions use as structs, the exported number and boolean constants as `#define` and a prototype for each function; an array parameter `a` is a pointer `a` and its length `a_length`. The header ends with checks that the C compiler lays every struct out as Perry does. [C Libraries](../language/c-libraries.md) has the types, the rules for memory and threads, and examples in C, Python, Go and Rust.

A native `staticlib` build also writes a manifest beside the archive, named with the archive's extension replaced: `libfoo.a` gets `libfoo.linkdeps.json`. The host passes the C compiler driver its `archive`, every `link_archives[].path` and every `link_args` entry; the arguments include the target’s system libraries (on Linux, `-lm -lpthread -ldl`). Supply any additional archives and frameworks required by `perry.nativeLibrary` packages.

The build also writes the program's atom image object beside the archive, `libfoo.a` gets `libfoo.atom_image.o`, and lists it under `link_objects` in the manifest. The host links it as an object file, not inside an archive: the runtime defines a weak fallback for the image symbol, so an archive member would never be pulled in. With `--no-link` the same object is written as `_perry_atom_image.o` next to the other objects. The image is laid out for the runtime archive the compile finds (`PERRY_RUNTIME_DIR`), so compile against the runtime the host links. An image laid out for a different runtime still works, but the runtime then copies the image into a table of its own instead of using it in place. To check the image is used, compile with `PERRY_SEED_IMAGE_VERIFY=1` in the environment and run the program: at startup it prints `perry-seed-image: atoms verified (N atoms, M slots, image storage)` to stderr, where `image storage` means the image is used in place and `heap storage` means it was copied.

The program's static shape seed image (the precomputed key lists and records of its object literals and classes) needs no extra step: it is part of the seed unit, which is inside the archive (with `--no-link`, the `_perry_static_shape_seeds.o` object the host already links). The program's archive member replaces the runtime's empty fallback, so the host gets the image from the link it already does. It takes no layout from the runtime archive, so it is used with any runtime build, including one with `native-host-objects` (external GC). To check it is used, compile with `PERRY_SEED_IMAGE_VERIFY=1` and run the program: it prints `perry-seed-image: seeds verified (N seeds, M nodes, born=true, ...)` to stderr, where `born=true` means the image was used.

## General Build and Platform Flags

| Flag | Description |
|---|---|
| `-o, --output <PATH>` | Output executable, bundle, shared library, archive, or object path. |
| `--platform node\|bun` | Select the JavaScript host global surface. `node` is the default; `bun` installs a real, stable `Bun === globalThis.Bun` namespace and, as JavaScriptCore does, makes a JS call in tail position (`return f(x)`) to another function with the same calling convention reuse its caller's frame on x86-64 and ARM64 macOS, iOS, tvOS, watchOS, visionOS and Linux, on x86-64 Windows, and on WebAssembly (`--target wasip1`, `wasip2` and `web`, through `return_call`, which the host must support), so deep tail recursion does not overflow the stack; such frames are then absent from `Error.stack` (Android, OpenHarmony, ARM64 Windows and arm64_32 watchOS keep every frame), and unbounded tail recursion loops (still stoppable by `worker.terminate()`) instead of throwing `RangeError`. A caller that passes the address of its own stack slots to a helper that may keep it (any but an audited few, such as `push` and object literals) keeps its frame, and `--debug-symbols` keeps every frame. |
| `--libc glibc\|musl` | Select Linux libc/linkage; `musl` upgrades the corresponding Linux target to a fully static headless build. |
| `--app-bundle-id <ID>` | Bundle identifier required by home-screen widget targets. |
| `--bundle-extensions <DIR>` | Discover and statically bundle native extension packages from a directory. |
| `--type-check` | Run the native TypeScript checker (`typescript` 7.1.2) before codegen. |
| `--min-windows-version 7\|8\|10` | Set the Windows PE compatibility floor; ignored for non-Windows targets. |
| `--windows-subsystem auto\|console\|windows` | Select the Windows PE subsystem instead of relying on import-based auto detection. |
| `--emit-intents <PATH>` | Write the manifest of the program's [`@tool` methods](../tools/overview.md) to `PATH`. |
| `--intents-format json\|markdown\|mcp\|swift` | Format of the `--emit-intents` manifest: Perry's JSON manifest (default), Markdown documentation, an MCP `tools/list` result, or a Swift App Intents source. `swift` needs a perry built with the `backend-swiftui` feature, as the default build is. |
| `--skip-swift-build` | For Apple widget targets, emit SwiftUI source and metadata without invoking `swiftc`. |
| `--p12-keystore <PATH>` / `--p12-password <VALUE>` | Select HarmonyOS HAP signing material. Prefer the corresponding environment/config sources for secrets. |
| `--harmonyos-cert <PATH>` | HarmonyOS application certificate chain. |
| `--harmonyos-profile <PATH>` | HarmonyOS signed provisioning profile. |
| `--harmonyos-key-alias <NAME>` | HarmonyOS keystore alias; defaults to `debugKey`. |

### Bun platform mode

`perry compile app.ts --platform bun` exposes Perry's implemented Bun APIs
through one real global namespace. Direct calls, extracted or destructured
methods, optional chaining, and computed property reads all resolve through the
same `Bun` object. The default `node` mode preserves the historical behavior:
`typeof Bun` remains `"undefined"`, while Perry's existing direct Bun shims and
imports from `"bun"` continue to work.

In this mode, `Bun.version` is Perry's runtime crate version, not a claimed Bun
release number. `Bun.isStandaloneExecutable` is always `true`, because Perry
produces standalone binaries. Unsupported properties are absent; a direct call
to an unsupported `Bun.*` member raises Perry's Bun compatibility error.

`Bun.spawn` supports the command-array and `{ cmd, ...options }` forms, piped
output consumers such as `child.stdout.text()`, lifecycle controls, and raw-fd
or `Bun.file` stdio. On POSIX targets, `Bun.Terminal` can attach a subprocess
to Perry's native PTY implementation; ConPTY-backed terminals are not yet
available on Windows.

Web APIs otherwise keep Node's behavior; the one runtime difference in this
mode is that a `Response` may carry a body under a null-body status (204, 205,
304), as in Bun:
`new Response("", { status: 204 })` and `Response.json(value, { status: 204 })`
succeed, where the default `node` mode throws Node's
`TypeError: Response constructor: Invalid response status code 204`.

## Embedding Assets

Bake static files (an SPA `dist/`, images, JSON, fonts, …) into the standalone
executable so it runs with no external files on disk (#5731).

| Flag | Description |
|------|-------------|
| `--embed <pattern>` | Embed a file, directory, or `*`/`**` glob (relative to the project root). Repeatable. Merged with `perry.embed` (package.json) and `[compile] embed` (perry.toml). |
| `--sea` | Opt into Perry's Node SEA asset profile. Enables the supported `node:sea` asset APIs for files added with `--embed`; ordinary embedded assets alone do not make `isSea()` true. CLI only; package and TOML profile settings are not supported. |
| `--bunfs-root <dir>` | Map an extracted Bun standalone root to `/$bunfs/root/`; mapped module paths resolve natively and literal file paths remain readable from the relocated executable. |
| `--asset-module <specifier=dir>` | Generate a virtual module whose default export maps every file below `dir` to a stable `$perryfs` handle. Repeatable; source maps are excluded. |

```bash
vite build
perry compile server.ts --embed "./dist/**" -o myapp
./myapp   # serves dist/ from memory — no dist/ folder needed
```

To expose the same registered files through `node:sea`, opt in explicitly:

```bash
perry compile server.ts --sea --embed "./dist/**" -o myapp
```

In this profile, `isSea()` is true, `getAssetKeys()` lists the embedded file
names, and `getAsset(key)` returns an `ArrayBuffer`; passing a
`TextDecoder`-supported encoding returns a string. `getAssetAsBlob()` returns a
`Blob` and accepts an optional `type`. `getRawAsset()` currently reports
unsupported because Perry cannot safely expose the executable's read-only
bytes as a mutable JavaScript ArrayBuffer.
Assets still live in the executable's read-only data; no Node executable or
temporary extraction is used. The profile is selected only with the `--sea`
CLI flag. Existing `perry.embed` and `[compile] embed` patterns remain ordinary
Perry assets unless `--sea` is also passed. This provides the `node:sea` asset
APIs only; it does not implement Node SEA's `useVfs` behavior for virtual-path
`node:fs` reads, directory reads, or module resolution.

Embedded files are reachable at runtime three ways:

```typescript,no-test
import { embeddedFiles, readEmbedded, isStandaloneExecutable } from "perry";
import { readFileSync } from "fs";

for (const f of embeddedFiles()) {
  // f.name (e.g. "dist/index.html"), f.size, f.type (MIME)
  app.get("/" + f.name, (_, reply) => reply.type(f.type).send(readEmbedded(f.name)));
}

// or via node:fs at the `$perryfs/<path>` virtual path:
const html = readFileSync("$perryfs/dist/index.html", "utf8");
```

`embeddedFiles()` is a function (not a bare value like Bun's `embeddedFiles`) so
that array methods dispatch on its result. `readEmbedded(path)` and `node:fs`
accept either the `$perryfs/<path>` virtual path or the embed-relative key.

C addons can read the same registry through `perry_vfs_read_file_v1`, declared
in `crates/perry-runtime/include/perry_vfs.h`:

```c
const uint8_t path[] = "$perryfs/message.txt";
const uint8_t *data = NULL;
size_t size = 0;
perry_vfs_status status =
    perry_vfs_read_file_v1(path, sizeof(path) - 1, &data, &size);
```

Compile the host with `--embed message.txt`. On `PERRY_VFS_OK`, `data` points to
immutable bytes that remain valid until process exit, including after the
executable moves. Do not free or modify them. Raw assets are not copied;
compressed assets may be decoded once on first access. Missing paths return
`PERRY_VFS_NOT_FOUND`; invalid arguments or UTF-8 return their corresponding
status and clear the non-null outputs. The API does not extract files or
intercept ordinary OS file reads, and is separate from Node-API. Perry exports
it whenever the host links an approved native addon.

Bun-compatible file-loader imports embed the referenced binary automatically
and bind the default import to its `$perryfs` path:

```typescript,no-test
import sound from "./sound.mp3" with { type: "file" };
```

For source extracted from a Bun standalone executable, mount its extracted
`root/` directory at Bun's original virtual prefix:

```bash
perry compile --bunfs-root ./fixture/root ./fixture/root/entry.js -o app
```

Static imports, re-exports, literal dynamic imports, literal `require()`, and
`import.meta.require()` calls below `/$bunfs/root/` resolve against that directory.
Perry canonicalizes
their real targets, so importing the same module through `./chunk.js` and
`/$bunfs/root/chunk.js` still initializes one module. Literal mapped file paths
are embedded under their original names and work through both `node:fs` and
`Bun.file()` after the extracted directory is removed. No host-level
`/$bunfs` directory or compatibility symlink is needed.

Bun bundles can load compiled chunks synchronously with
`import.meta.require("./chunk.js")` or `import.meta["require"]("./chunk.js")`.
Both return the module namespace immediately and initialize the target once,
at its first load. Computed paths use the existing bounded synchronous
`require(expr)` resolver; unknown targets throw `MODULE_NOT_FOUND` at the call.

Some build pipelines inject a generated module rather than writing it into the
source checkout. Reproduce that file-map step with `--asset-module`. Perry
sorts the directory walk, preserves each `{ type: "file" }` edge, and keeps the
generated source in its cache rather than modifying the checkout.

For the pinned OpenCode source graph, build the upstream web UI first, then
compile from `packages/opencode`'s package root:

```bash
bun run --cwd packages/app build
perry compile packages/opencode/src/index.ts \
  --asset-module 'opencode-web-ui.gen.ts=../app/dist' \
  -o opencode
```

The first command is the upstream preparation step; Perry reproduces only the
deterministic `opencode-web-ui.gen.ts` file map. A missing/empty `dist` or a
missing generated import fails with a remediation message instead of becoming
an unresolved-import warning. Run the preparation command for every source
revision so the generated inputs cannot be stale.

Every compile also writes `<cache-dir>/assets.json`, a deterministic report of
text, JSON, file-loader, WASM, and explicitly embedded assets. It records the
packaged handle, project-relative source origin, byte size, SHA-256 digest, and
the generating asset module where applicable.

> **Note**
> `node:fs` consults the embedded registry *before* disk, and a bare
> embed-relative key matches too — so `readFileSync("dist/index.html")` returns
> the **embedded** bytes even if a `dist/index.html` exists on disk next to the
> binary. Read a real on-disk file by absolute path, and use the explicit
> `$perryfs/<path>` form when you specifically mean the embedded copy.
>
> Every read-only open follows the same rule: `openSync`, `fs.promises.open` and
> `createReadStream` serve the embedded bytes. Opening with a write flag goes to
> disk. An embedded descriptor has no OS file behind it, so it cannot be passed as
> a child process's `stdio`.
>
> Embedding supports host builds on macOS, Linux, and Windows. Windows uses
> LLVM clang to emit a COFF registration object; set `PERRY_LLVM_CLANG` when
> the matching clang is not first on `PATH`. Cross-target embedding is not
> currently supported.

## Debug Flags

| Flag | Description |
|------|-------------|
| `--print-hir` | Print HIR (intermediate representation) to stdout |
| `--trace <STAGES>` | Dump IR at one or more pipeline stages. Comma-separated: `hir` (post-transform HIR), `llvm` (per-module `.ll` into `.perry-trace/llvm/`), or `all` |
| `--focus <NAME>` | Restrict `--trace hir` to functions/methods/classes whose name contains `NAME`, suppressing import/export/init noise. Implies `--trace hir` if no stage is given |
| `--no-link` | Produce `.o` object file(s) only, skip linking. The objects are written to `-o` — verbatim for a single-module program, otherwise into `-o`'s directory under module-derived names, since one `-o` cannot name several files. With no `-o` they land in the current directory. Each path is printed as `Wrote object file: <path>` |
| `--no-codegen` | Skip the `package.json` `perry.codegen` build-time steps (also `PERRY_SKIP_CODEGEN=1`). See [Project Configuration](../getting-started/project-config.md) |
| `--keep-intermediates` | Keep `.o` and `.asm` intermediate files |
| `--debug-symbols` | Retain symbols/DWARF (and emit a Windows PDB) instead of stripping the result, and emit a DWARF **line table** mapping machine code back to your `.ts` lines so debuggers can set breakpoints. See [Source-level debugging](debugging.md). |
| `--native-debug` | Check the memory of files that start with `"use native"` while the program runs. It stops at an index outside of an array, a use after `free`, a second `free`, a `null` used as an object, a value that does not fit its declared type and a second `join` of a thread, naming the line in your file, and it lists what was never freed and every thread that was never joined when it ends. The checks work on every thread. For macOS and Linux; slower, and freed memory is never reused. |
| `--native-sanitize <thread\|address>` | Build the code of files that start with `"use native"` with a sanitizer of LLVM, which reports while the program runs. `thread` (ThreadSanitizer) reports two threads that use the same memory with nothing that orders them. `address` (AddressSanitizer) reports memory that is used after `free`, freed twice or outside of what was allocated. Only native code is watched, and a report names the native function. For programs on macOS and Linux, not for libraries and not with `--target`; clang and its sanitizer libraries (compiler-rt) link the program, clang 23 is the one that is tested. Not together with `--native-debug`. See [Native files](../language/native-files.md#sanitizers). |
| `--debug` | Debug build: compile as fast as possible, at the cost of a slower program. Generated code is not optimized (LLVM `-O0`); the program behaves as in a normal build. A native Linux (glibc) build links with lld when `ld.lld` 13 or newer is on `PATH`, without the startup layout order; `PERRY_LINK_LLD=off` keeps the system linker. Also `PERRY_DEBUG_BUILD=1` or `debug = true` in perry.toml `[build]`; an explicit `PERRY_LL_OPT_LEVEL` wins. On a very large program the whole-program analysis stops at a fixed budget and the program is compiled without it; a line says so, and later builds skip the attempt until modules, imports, exports or declarations change. `--facts`, `--facts-budget`, `PERRY_FACTS_MODE` and `PERRY_FACTS_MAX_WORK` override that budget. On Linux the compiler process does not use transparent huge pages in a debug build; `PERRY_HUGE_PAGES=on` keeps them, `PERRY_HUGE_PAGES=off` turns them off in any build, and an exported `MIMALLOC_ALLOW_THP` is followed. The program is not affected. `perry dev` builds this way. Not the same as `--debug-symbols`, which keeps symbols and changes no optimization. |
| `--function-source <full\|header>` | How much `Function.prototype.toString` source to keep. `full` (default) stores interned original source (nested functions share one module blob). `header` stores `function name(params) { /* source elided */ }` instead — enough for name/parameter extraction, much smaller. Also `PERRY_FUNCTION_SOURCE`. |
| `--no-cache` | Disable the per-module object cache for this build; also `PERRY_NO_CACHE=1`. |
| `--cache-dir <PATH>` | Override the machine-local cache root; see [Cache Directory](cache-dir.md). |
| `--verify-native-regions` | Run native-representation lowering invariants and force codegen instead of cache reuse. |
| `--disable-buffer-fast-path` | Disable native Buffer/Uint8Array load/store lowering for A/B diagnosis. |
| `--explain-lowering` | Emit a type-lowering evidence report; implies native-region verification. |
| `--opt-report[=json]` | Report which values Perry could **not** statically type, why, and whether you can fix it. Text by default; `--opt-report=json` emits a stable schema for tooling. Also settable via `PERRY_OPT_REPORT=1` |
| `--emit-types <DIR>` | Experimental: write each module's source into `DIR` with the types Perry proved inserted as TypeScript annotations. See below. |
| `--statepoint-report[=json]` | Report native-stack GC root pressure: calls with live roots, audited non-collecting calls omitted, relocations, plain-map fallbacks, and live-root widths. Research-only; reports the mandatory native statepoint backend (the plain stack-map and explicit-bridge modes it also named are gone) |

The `--trace`/`--focus` pair localizes "compiled to the wrong thing" bugs:
`perry compile foo.ts --trace hir,llvm --focus parseRow` dumps just the
`parseRow` function's lowered HIR and the module's LLVM IR, so you can see
which stage corrupted it without scrolling a full-module dump. `--trace llvm`
forces a full recompile (the object cache otherwise skips codegen for
unchanged modules, leaving the trace dir empty).

### `--opt-report` — why a value stayed boxed

Perry's speed comes from proving static types and selecting unboxed
representations (see the
[representation-selection RFC](https://github.com/PerryTS/perry/blob/main/docs/representation-selection-rfc.md)).
When a proof fails the value stays NaN-boxed and the fast paths silently do
not fire. `--opt-report` is the representation-selection analogue of LLVM's
`-Rpass-missed` remarks: it prints what was proven, what was not, and which
rule made the call.

```console
$ perry compile batch.ts -o batch --opt-report
Representation summary
----------------------
  Ptr<Shape>          0 selected /    4 denied   (0% of 4 candidates)
  I32/U32/Str         3 selected /    0 denied   (100% of 3 candidates)
  specialized ABI     0 selected /    3 denied   (0% of 3 candidates)
  TOTAL            3 values unboxed, 7 left Boxed

*** Ptr<Shape> promoted 0 of 4 candidates in this build. ***
    Every candidate was denied; the rules are in collectors/ptr_shape.rs.
...
  batch.ts :: local `acc` [loop depth 0]
      in function totalsRow -> Boxed
      ptr-shape rule 2 (containment)
      returned from this function. Return positions do not carry a shape
      fact yet, so returning a record forfeits its proof.
```

Each denied value carries:

- **Position** — `local`, `param`, `return`, `field`, or `alloc-site` (an
  object literal that is never bound to a local, the `.map(x => ({...}))`
  idiom).
- **The rule that denied it**, in the collector's own numbering, so you can
  check it against the named source file.
- **An actionability tier**: *Fixable in your source* (stop reassigning it,
  don't capture it in a closure), *Inherently polymorphic* (correctly boxed —
  no action), or *Perry limitation* (not your code; names the tracking issue
  where one exists).
- **A hotness proxy.** Loop-nesting depth **and**, separately, whether the
  enclosing region is an iterating builtin's callback. The two are reported
  as distinct columns on purpose: a `map`/`sort`/`reduce` callback has no
  loop of its own but runs once per element, so loop depth alone ranks it
  last. Neither is a profile — they are static proxies.

Wins are reported alongside the misses, so the ratio is visible rather than
just the complaints.

**It is observational only** — emitted code is byte-identical with the flag
on and off. Like `--trace llvm`, it disables build and object cache reuse for
its own run, because a cache hit skips codegen entirely and there would be
nothing to report. The report goes to **stderr**, so it never mixes into a
`--format json` payload or your program's piped output.

Values are identified by **function and binding name**: Perry's HIR keeps
names through lowering but drops source positions, so there is no `file:line`
yet. `--opt-report=json` carries the same data under `schema_version: 1`;
diffing two builds' JSON is a cheap CI check against a representation
silently regressing to zero.

### `--emit-types` — write the proven types back out (experimental)

`--emit-types <DIR>` is the positive half of the same analysis. Each module
with at least one proven binding is written to `DIR` at its project-relative
path, with an annotation inserted on the declaration of every local Perry
proved: `number` for canonical integer slots, `string` for canonical string
slots whose initializer and every later write are runtime strings (not
`o.toString()` on a receiver that may define its own `toString`), and `number[]` for `Ptr<NumArray>` locals. A function whose
whole-program signature Perry proves (its typed `$sig` body is its only body)
also gets `number` (or `number[]` for an Array whose elements are all Numbers)
on each proven parameter written as a plain name, and on its return type after
the `)` of its parameter list, whatever the parameters look like, when the body
follows it. Only function declarations carry such a signature: a function
expression (`const f = function () {}`) or an arrow is a closure and gets no
parameter or return annotation. A parameter list holding a template literal, a
`/`, or a generic `<T>` gets no return annotation. `.js`/`.mjs`/`.cjs`/`.jsx`
modules are written as `.ts`/`.mts`/`.cts`/`.tsx`.

```console
$ perry compile label.js -o label --emit-types typed
--emit-types: 4 annotation(s) in 1 file(s) under typed
$ cat typed/label.ts
function label(k: number): number {
  const s = "item";
  let parts: string = "";
  for (let j: number = 0; j < k; j++) parts += s;
  return parts.length;
}
console.log(label(3));
```

A binding is annotated only when the proof covers it unconditionally: a
binding without a proof, one two analyses disagree on, one whose integer
proof rests on a typed-array read coerced with ToInt32 (it may hold
`undefined`), a local of a function
that also has a specialized-ABI clone, a destructuring pattern, a `for…of`
head, a later declarator of a list, an already-annotated binding, and a `const`
whose initializer starts with a literal (TypeScript gives it the literal type,
which a computed key such as `obj[K]` needs) are left as written. A `Ptr<Shape>` local gets its class name when the class is
declared once, at the start of a line, in the same module, has no type
parameters, and its name appears nowhere else in the module but after `new` or
`instanceof` (so no type parameter, alias or local can shadow it), or the object type of its record literal (`{ x: number; s: any; }`,
`number` only for fields whose every store is proven numeric) when the source
literal spells out every key itself; a `{}` filled in by later stores keeps no
annotation. CommonJS
modules Perry wraps are skipped. The build behind `--emit-types` inlines no call,
since an inlined call no longer reaches its callee: a signature proven
without that call would contradict the source, such as `x: number[]` on a
function also called with a string. The inliner's other passes still run. The compile fails, writing nothing, when a
destination would replace any input source or resolves outside `DIR` through a
symlink. The annotations are bounded by the proof rate
`--opt-report` measures, so most bindings in dynamic code stay unannotated.
`scripts/emit_types_accuracy.py` measures the annotations against real code:
it erases the types of `.ts` files with Node, compiles the result, and compares
each emitted annotation with the one the author wrote; with `--tsc`, it also
counts the type errors an annotation adds to the file.

## Output Optimization

| Flag | Description |
|------|-------------|
| `--minify` | Minify and obfuscate output (`perry run web-legacy` enables it; no effect, with a warning, for `--target web`) |
| `--brotli` | With `--target web`, also write a Brotli copy of each page file ([details](#precompressed-output)) |
| `--wasi-preview <1\|2>` | With `--target wasi`, the WASI preview to build: `2` (default) is a WASI 0.2 component, `1` a preview 1 core module. `--target wasip1` is a deprecated spelling of `--target wasi --wasi-preview 1` and warns; a target or triple that contradicts the flag, and any other target, is an error |
| `--march <CPU>` | CPU baseline for the generated machine code. Unset, every build targets its triple's fixed baseline, whatever machine builds it: `x86-64-v3` (AVX2) on x86-64 Linux, macOS and Windows, `apple-m1` on Apple silicon macOS, the architecture's LLVM baseline elsewhere (armv8-a on aarch64 Linux). Accepts an LLVM CPU name (`x86-64-v2`, `x86-64-v4`, `znver4`, `apple-m2`, …), `native` (opt in to the build machine's full instruction set; the binary then only runs on CPUs with every extension that machine has, e.g. AVX-512), or `generic` (the architecture's LLVM baseline, x86-64 v1 on x86-64). Also settable via `PERRY_TARGET_CPU` or perry.toml `[build] march`; `[build] native_tuning` `true`/`false` is shorthand for `native`/`generic`. Applies to app code; the runtime and stdlib archives are built at the target's default baseline. |
| `--features <LIST>` | Define comma-separated compile-time `__feature_NAME__` constants for dead-code elimination. |
| `--no-auto-optimize` | Use the prebuilt full runtime/stdlib instead of rebuilding the smallest reachable feature set. |
| `--fast-math` | Permit floating-point reassociation; see [Fast-math](fast-math.md). |
| `--facts production\|off\|dev` | Choose the normal analysis (default), skip analysis or stop at the first unknown value. See [Whole-program analysis](whole-program-analysis.md). |
| `--facts-budget <UNITS\|unlimited>` | Set a work budget (default: unlimited). Zero also means unlimited. |
| `--facts-memory <GB\|unlimited>` | The memory the compiler may hold during the whole-program analysis (default: half of the computer's or container's memory, or what code generation may hold if that is less). Past it the program is built without the analysis. See [Whole-program analysis](whole-program-analysis.md#the-memory-limit). |
| `--facts-stop-at <N>` | In dev mode, stop at unknown number N (default 1). |
| `--facts-list-unknown` | In dev mode, list all unknown values and continue. |
| `--fp-contract off\|on\|fast` | Control fused multiply-add contraction separately from reassociation. |
| `--record-function-order` | Build a binary that appends each compiled function's name to `$PERRY_FUNCTION_ORDER_OUT` the first time it runs; see [Function Order](function-order.md). |
| `--function-order <FILE>` | Place the functions a recording listed first and together, in list order, so startup code shares pages; unknown names are ignored. See [Function Order](function-order.md). |

Minification strips comments, collapses whitespace, and mangles local variable/parameter/non-exported function names for smaller output.

### Size-optimized builds

For the smallest possible native binaries, two opt-in environment variables
rebuild the auto-optimized runtime/stdlib archives tuned for size instead of
speed (they require a Perry workspace checkout, like the rest of
auto-optimize):

| Variable | Description |
|----------|-------------|
| `PERRY_SIZE_OPT=z` (or `s`) | Rebuild the runtime/stdlib at `-C opt-level=z`/`s` instead of `3`. Roughly halves a small program's binary at some runtime-speed cost (compute-heavy inner loops can run ~2-3× slower). Size-optimized and normal archives are cached independently. |
| `PERRY_SIZE_LTO=fat` | Additionally run whole-archive fat LTO over the rebuilt archives (slower rebuild, smaller binary). Only meaningful together with `PERRY_SIZE_OPT`. |
| `PERRY_SIZE_PANIC=abort-immediate` | Additionally rebuild the Rust standard library with the `immediate-abort` panic strategy when auto-optimize proves that no UI/thread/plugin callback needs unwinding, removing the unwind tables. (std's backtrace symbolizer is absent from every build: the workspace builds std without its `backtrace` feature.) Requires a nightly toolchain (`-Zbuild-std`); only meaningful together with `PERRY_SIZE_OPT`. A Rust-level internal panic then aborts without a symbolized backtrace — JS `throw`/`catch`, `finally`, error stacks and `uncaughtException` are unaffected. |

A `console.log` hello world on macOS arm64: 4.03 MB default → 2.17 MB with
`PERRY_SIZE_OPT=z PERRY_SIZE_LTO=fat` → 1.87 MB adding
`PERRY_SIZE_PANIC=abort-immediate`. Programs that use more of the runtime
shrink less, proportionally.

## Testing Flags

| Flag | Description |
|------|-------------|
| `--enable-geisterhand` | Embed the [Geisterhand](../testing/geisterhand.md) HTTP server for programmatic UI testing (default port 7676) |
| `--geisterhand-port <PORT>` | Set a custom port for the Geisterhand server (implies `--enable-geisterhand`) |

## Runtime Flags

| Flag | Description |
|------|-------------|
| `--enable-js-runtime` | Enable V8 JavaScript runtime for unsupported npm packages |
| `--enable-wasm-runtime` | Force-link the wasmi WebAssembly host runtime (auto-detected when `WebAssembly.*` is referenced; needed only when loading via dlopen / FFI without a static reference) |
| `--type-check` | Enable type checking via TypeScript |
| `--strict-eval` | Legacy compatibility option; current dynamic-code lowering does not enforce a general rejection gate. See [dynamic code limits](../language/limitations.md#dynamic-code-and-module-loading). |
| `--allow-computed-builtin-writes` | Let a store under a run-time key (`obj[key] = f`) replace a built-in that the program calls directly, such as `Buffer.from` or `setTimeout`, instead of throwing a `TypeError`. Also `PERRY_ALLOW_COMPUTED_BUILTIN_WRITES=1`. See [replacing built-in functions](../language/limitations.md#replacing-built-in-functions). |
| `--strict-dynamic-import` | Reject unresolved asynchronous import specifiers during module collection. Supported resolvable forms and synchronous `require()` are unaffected. `PERRY_ALLOW_EVAL=1` disables this check. |
| `--strict-unimplemented` | Fail at compile time when a recognized but unimplemented Node/stdlib API is referenced instead of emitting a deferred runtime error. |
| `--emit-attest` | Emit `<binary>.attest.json`; see [Binary attestation](emit-attest.md). |
| `--emit-sandbox` | Emit the platform sandbox sidecar; see [Sandbox profiles](emit-sandbox.md). |
| `--lockdown` | Refuse reachable arbitrary-code-execution surfaces; see [Lockdown](lockdown.md). |

`--type-check` requires a project `tsconfig.json` and the verified TypeScript release: install with `npm install --save-dev typescript@7.1.2`. It reports configuration errors (including options TypeScript has removed, such as `baseUrl`), syntax errors, and type errors, and stops compilation on errors. If TypeScript is missing or has an unsupported version, Perry warns and continues without checking. Perry uses the nearest `node_modules/typescript`, or the `tsc` in `PATH` when the project has none. The compiler's IPC protocol has no version handshake, so other versions are explicitly refused before IPC.

## Environment Variables

| Variable | Description |
|----------|-------------|
| `PERRY_LICENSE_KEY` | Perry Hub license key for `perry publish` |
| `PERRY_APPLE_CERTIFICATE_PASSWORD` | Password for .p12 certificate |
| `PERRY_TARGET_CPU` | CPU baseline for generated machine code (same values as `--march`; `--march` wins over the env var, which wins over perry.toml `[build] march`; unset = the target's fixed baseline) |
| `PERRY_NO_UPDATE_CHECK=1` | Disable automatic update checks |
| `NO_UPDATE_NOTIFIER` | The same, using the ecosystem-wide spelling |
| `PERRY_UPDATE_MODE` | `off`/`notify`/`prompt`/`auto` for one run — see [Updates](updates.md) |
| `PERRY_UPDATE_SERVER` | Custom update server URL |
| `CI=true` | Auto-skip update checks (set by most CI systems) |
| `RUST_LOG` | Debug logging level (`debug`, `info`, `trace`) |
| `PERRY_FACTS_MODE` | Same modes as `--facts`. The flag takes precedence. |
| `PERRY_FACTS_MAX_WORK` | The whole-program analysis's work budget, same as `--facts-budget` (0 = unlimited; the flag wins) |
| `PERRY_FACTS_MAX_MEMORY` | The memory limit of the whole-program analysis in gigabytes, same as `--facts-memory` (0 = unlimited; the flag wins) |
| `PERRY_CODEGEN_MEMORY_MB` | The memory in megabytes that the compiler process tries to stay within. With less, Perry generates fewer parts of the code at once and stops the whole-program analysis sooner; one part always runs, so a very large module can exceed it. Default: from the memory that is free |
| `PERRY_PROGRAM_FACTS=0` | No whole-program analysis, same as `--facts off` |
| `PERRY_OPT_REPORT` | `1`/`text` or `json` — same as `--opt-report[=json]`, for driving the report from an environment where adding a flag is awkward |

The native-stack GC root-pressure report has **no** environment spelling: use
`--statepoint-report[=json]`. The `PERRY_STATEPOINT_REPORT` variable is set by
the driver to carry that flag to the codegen workers and is not read as user
input — it was a fifth GC env knob with no CI arm, and was deleted under
CLAUDE.md's GC knob kill policy.

## Configuration Files

### perry.toml (project)

```toml
[project]
name = "my-app"
entry = "src/main.ts"
version = "1.0.0"

[build]
out_dir = "build"

[compile]
# Embed static assets into the standalone executable (same as repeated --embed).
embed = ["./dist/**"]

[app]
name = "My App"
description = "A Perry application"

[macos]
bundle_id = "com.example.myapp"
category = "public.app-category.developer-tools"
minimum_os = "13.0"
distribute = "notarize"  # "appstore", "notarize", or "both"

[ios]
bundle_id = "com.example.myapp"
deployment_target = "16.0"
device_family = ["iphone", "ipad"]

[android]
package_name = "com.example.myapp"
min_sdk = 26
target_sdk = 34

[linux]
format = "appimage"  # "appimage", "deb", "rpm"
category = "Development"
```

### ~/.perry/config.toml (global)

```toml
[apple]
team_id = "XXXXXXXXXX"
signing_identity = "Developer ID Application: Your Name"

[android]
keystore_path = "/path/to/keystore.jks"
key_alias = "my-key"
```

## Examples

```bash
# Simple CLI program
perry main.ts -o app

# iOS app for simulator
perry app.ts -o app --target ios-simulator

# visionOS app for simulator
perry app.ts -o app --target visionos-simulator

# Web page (a directory; `web-runtime` and `wasm` are older names)
perry app.ts -o dist --target web

# Plugin shared library
perry plugin.ts --output-type dylib -o plugin.dylib

# iOS widget with bundle ID
perry widget.ts --target ios-widget --app-bundle-id com.example.app

# Debug compilation
perry app.ts --print-hir 2>&1 | less

# Verbose compilation
perry compile app.ts -o app -vvv

# Type-checked compilation
perry app.ts -o app --type-check

# The previous browser backend, for one more release
perry app.ts -o app.html --target web-legacy
perry app.ts -o app.wasm --target web-legacy    # raw module, no bridge
perry app.ts -o app.html --target web-legacy --minify
```

## Next Steps

- [Commands](commands.md) — All CLI commands
- [Platform Overview](../platforms/overview.md) — Platform targets

## Typed-feedback profile replay

`--typed-feedback-profile <path>` supplies an **advisory** profile to native LLVM
lowering. Default builds do not read a profile. The first supported observation,
`numeric_array_element`, can select the existing guarded numeric-array read at
an otherwise generic checked `array[index]` site. Already specialized reads and
other site/observation kinds are ignored and explained.

Capture a workload, then replay it with the **same compiler executable, source,
target and lowering options**:

```bash
PERRY_TYPED_FEEDBACK=1 perry compile app.ts -o app-capture \
  --typed-feedback-sites typed-feedback-sites.json
PERRY_TYPED_FEEDBACK_TRACE=typed-feedback-trace.json ./app-capture
python3 scripts/typed-feedback-profile.py \
  --sites typed-feedback-sites.json --trace typed-feedback-trace.json \
  -o typed-feedback-profile.json
perry compile app.ts -o app \
  --typed-feedback-profile typed-feedback-profile.json --explain-lowering
```

The conversion utility is in the Perry source checkout. Pair the catalog with
the trace from that exact capture build. It retains only observed numeric array
reads and excludes runtime addresses, shape IDs and method identities. A trace
without supported observations produces a diagnostic instead of an empty profile.
The capture build must enable `PERRY_TYPED_FEEDBACK` at compile time; enabling it
only when running a normal binary cannot restore omitted instrumentation.

The JSON replay schema is version 1:

```json
{
  "schema_version": 1,
  "compiler": "sha256:<exact compiler executable hash>",
  "modules": [{
    "identity": {
      "module": "app.ts",
      "source_hash": "sha256:<source bytes hash>",
      "hir_hash": "<stable post-transform HIR hash>",
      "lowering_hash": "<compiler lowering-input fingerprint>",
      "target": "x86_64-unknown-linux-gnu"
    },
    "sites": [{
      "site_id": 123,
      "function": "perry_fn_app_ts__read",
      "kind": "array_element",
      "operation": "array[index]",
      "observation_kind": "numeric_array_element"
    }]
  }]
}
```

Use generated identities, rather than copying this illustrative site ID. Site
IDs identify deterministic lowering sites within an exact module/compiler/input
combination; function, kind and operation must also match. The lowering hash
includes target CPU/features, codegen settings and imported capabilities using
the object cache's complete input fingerprint. Capture instrumentation and
native-region reporting/verification are excluded so they can vary during replay.
Even a comment-only source change invalidates the source hash, and rebuilding
Perry invalidates the compiler hash without needing a version bump. No
cross-version or best-effort stale replay is attempted.

Malformed or unreadable explicit input is a compilation error naming the profile
and how to create it. Well-formed schema/compiler/target/source/HIR/options
mismatches, unknown modules/sites, duplicate identities and unsupported
observations are ignored for specialization. Each rejected fact is reported on
stderr with its reason. Accepted and rejected facts also appear in native-rep
artifacts (`PERRY_NATIVE_REPS=1`) and `--explain-lowering`'s typed-path evidence and
reason counts. Replay and catalog builds bypass build/object cache reuse to
produce evidence from this compilation. Artifact filenames and report paths have
run-specific nonces; decisions and lowering are deterministic for identical inputs.

Profiles and TypeScript annotations never authorize an unchecked operation.
Every replay-selected read rechecks the live receiver, array representation,
descriptors/prototype state and bounds with the existing numeric-array runtime
guard. Strings, holes, changed layouts, non-array receivers and other guard
failures use the original boxed JavaScript fallback, with no added number
coercion. Replay does not relax ownership, alias, lifetime or method-identity
checks. Native-region verification requires a consumed fresh replay fact,
a matching runtime guard and an explicit fallback/materialization record for
every claimed profile selection.

## Unused re-export collection

Collection prunes unused `export { name } from`, `export * from`, and namespace
re-export edges by default when the exporting file and every static dependency
of the omitted target are proven free of side effects. Perry honors
`sideEffects: false` and arrays of `*`, `**`, and `?` globs. Without a contract,
Perry recognizes inert declarations such as literal constants, functions, and
pure forwarding barrels, including first-party modules. Calls, binding/property
reads, classes, destructuring, and other unproven initialization retain the module.
Explicit effectful contracts and unsupported patterns override this inference.
CommonJS, unresolved dependencies,
and cyclic static dependency trees conservatively retain the edge. Keeping cycles
preserves initialization order even when exported variables read each other.
This pass does not remove direct
imports used by module code or individual declarations. An `import { x }; export { x }`
pair is first normalized to a re-export only in barrels whose runtime imports
are bare imports or named bindings forwarded through local export lists, and
whose entire static dependency tree is proven free of side effects and cycles.
If a bare import repeats a dependency of a forwarded binding, that dependency
can be collected on demand through the binding. A repeated bare import of a
package with `sideEffects: false` is dropped or moved even when the module has
an effect. Independent bare imports stay in the graph. Cyclic barrels retain
their original imports so normalization cannot change their initialization
entry point.
Imports with attributes, nonstandard phases, or package aliases retain their original resolution.
Namespace and dynamic imports retain the
complete exported surface, and existing dynamic initialization stays deferred.

Set `PERRY_NO_REEXPORT_PRUNE=1` to disable this collection pass for an A/B build.
The compile summary reports unique omitted modules in the proven static
dependency trees, excluding modules retained by another importer.

Set `PERRY_COLLECT_ONLY=1` to stop after collection and write `<cache-dir>/audit.json`
and `module-graph.json` (paths, eager/deferred initialization, and pruned count)
without generating objects or linking an executable. This mode bypasses the
finished-build cache and runs normal collection/preflight checks. For example:

```sh
PERRY_COLLECT_ONLY=1 perry compile src/index.ts --cache-dir /tmp/graph-after
PERRY_COLLECT_ONLY=1 PERRY_NO_REEXPORT_PRUNE=1 perry compile src/index.ts --cache-dir /tmp/graph-before
```


### Linux hot text, including the Rust runtime

Ordering changes layout only: every unlisted function remains available at the
same optimization level. Normal builds without an order keep the original
link arguments and startup code.

For a hot runtime profile, compile with `PERRY_KEEP_SYMBOLS=1`, then run
`scripts/record_function_order.py -o app.order -- ./app representative-args`.
The companion recorder samples the whole executable with Linux perf and emits
raw ELF names, including Rust runtime and stdlib archive functions. Each sampled
code body includes all of its symbol aliases, so a folded Rust function still
selects its canonical input section. Aliases stay adjacent and the byte estimate
counts each existing body once; no function copies are introduced. The default
coverage is 90% of executable samples; use `--coverage` to choose another
fraction. Shared-library code is excluded. The existing
`--record-function-order` build still records exact generated first-call order
with `PERRY_FUNCTION_ORDER_OUT`; its binary can also be sampled by the companion,
but a plain symbol-preserving binary avoids instrumentation in the sample run.

Apply either list with `--function-order app.order`. On Linux the linker places
listed generated and Rust function sections together at the beginning of text,
retains ordinary ELF alignment and backs only complete aligned 2 MiB pages
inside the selected prefix after PIE relocation. Partial boundary pages retain
their original file mapping. No padding is inserted between selected and
unlisted code; rodata, RELRO and writable LOADs keep ordinary page alignment.
A prefix smaller than 2 MiB returns before policy reads, copying or collapse.
For eligible pages, startup tries file-backed `MADV_COLLAPSE`; if unavailable it
prepares an anonymous executable copy and moves it into place. The additional
anonymous memory is bounded by complete selected pages, rather than total
text size. qb6 lacks `CONFIG_READ_ONLY_THP_FOR_FS`, so file collapse returns
`EINVAL` there and the anonymous fallback is required for eligible prefixes. System or process THP disablement skips the operation. Linux kernels
without collapse support can still allocate THP via `MADV_HUGEPAGE`.
On other targets there is no huge-page startup call.
Unknown names remain harmless; ELF linker metacharacters are rejected.
