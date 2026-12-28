//! Public types for the compile pipeline.
//!
//! Extracted from `commands/compile.rs` in v0.5.1019 (file-size CI gate).
//! Re-exported from `compile.rs` so existing `commands::compile::*`
//! paths (used by `commands::sandbox_profile`,
//! `commands::compile::sandbox_buildrs`, and the sibling sub-modules
//! via `super::CompilationContext` etc.) keep resolving.

use clap::Args;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::PathBuf;

use perry_hir::ModuleKind;
use serde::{Deserialize, Serialize};

/// Format of the `--emit-intents` manifest.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum IntentsFormat {
    /// Perry's manifest (`perry_intents`), every `@tool` field verbatim.
    #[default]
    Json,
    /// Human-readable documentation, one section per tool.
    Markdown,
    /// An MCP `tools/list` result with a JSON Schema per tool.
    Mcp,
    /// A Swift App Intents source calling `perry_intent_dispatch`.
    Swift,
}

/// JavaScript host compatibility surface exposed to compiled code.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum JavaScriptPlatform {
    /// Preserve Perry's Node-compatible globals (the historical default).
    #[default]
    Node,
    /// Install a real `globalThis.Bun` namespace backed by Perry's Bun shims.
    Bun,
}

/// How the whole-program analysis (the facts) is used (`--facts`, owner
/// 2026-12-17). See docs/src/cli/whole-program-analysis.md.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum FactsMode {
    /// The default: the analysis runs within its work budget
    /// (`--facts-budget`, default none); past it the program is compiled
    /// without whole-program optimization and the build still finishes.
    Production,
    /// No whole-program analysis (`PERRY_PROGRAM_FACTS=0`).
    Off,
    /// For perry's developers: no budget, and the analysis stops at the
    /// first value it cannot know (`--facts-stop-at`), naming it; with
    /// `--facts-list-unknown` it lists every such value instead.
    Dev,
}

/// Browser parser/evaluation goal, explicit and independent of path syntax.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum NativeBrowserCodeType {
    Script,
    Module,
}
impl NativeBrowserCodeType {
    pub fn hir(self) -> perry_hir::BrowserCodeType {
        match self {
            Self::Script => perry_hir::BrowserCodeType::Script,
            Self::Module => perry_hir::BrowserCodeType::Module,
        }
    }
}

/// Result of a successful compilation
pub struct CompileResult {
    pub output_path: PathBuf,
    pub target: String,
    pub bundle_id: Option<String>,
    // #854: set by every target builder to record library-output shape; not
    // currently read back, but part of the CompileResult contract.
    #[allow(dead_code)]
    pub is_dylib: bool,
    /// V2.2 codegen cache stats from this build, when the cache was enabled.
    /// `None` when disabled (`--no-cache`, `PERRY_NO_CACHE=1`, or bitcode-link mode).
    /// Tuple is `(hits, misses, stores, store_errors)`.
    pub codegen_cache_stats: Option<(usize, usize, usize, usize)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkCacheStats {
    pub linked: bool,
    pub skipped: bool,
    pub object_fingerprints_used: usize,
    pub object_files_hashed: usize,
    pub external_inputs_hashed: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildCacheStats {
    pub hit: bool,
    pub reason: String,
}

// Helpers moved to sub-modules:
// - `target_bundle_section`, `toml_string`, `toml_build_number`,
//   `package_bundle_id_from_input`, `read_app_metadata`,
//   `rust_target_triple` → `app_metadata.rs`
// - `write_audit_manifest`,
//   `allowlist_matches`, `write_audit_manifest_logging_failures`
//   → `audit_manifest.rs`

/// In-memory TypeScript AST cache used by `perry dev` to skip reparsing
/// unchanged files across rebuilds in a single dev session.
///
/// Keyed by canonical path. Staleness check is a full source byte comparison
/// — if the bytes match what we parsed last time, reuse the cached `Module`;
/// otherwise reparse and replace the entry. Content-addressed invalidation
/// means formatter-on-save that rewrites trivia invalidates us correctly,
/// and we never get confused by mtime weirdness (git checkout, touch, etc.).
///
#[derive(Args, Debug)]
pub struct CompileArgs {
    /// Input TypeScript file
    pub input: PathBuf,

    /// Output executable name, or a directory for `--target web` (default: dist)
    #[arg(short, long)]
    pub output: Option<PathBuf>,

    /// Replace an unbound identifier or dotted name with a JS expression (repeatable)
    #[arg(long, value_name = "NAME=EXPR")]
    pub define: Vec<String>,

    /// Bake module source paths relative to this directory instead of their
    /// build location (also via `PERRY_SOURCE_ROOT`). A module at `<DIR>/a/b.js`
    /// sees `<TARGET>/a/b.js` in `__dirname`, `__filename`, `import.meta.*`,
    /// `require` resolution, stack-frame labels and runtime error text, so the
    /// program no longer depends on the directory it was built in. Compile-time
    /// file access is unchanged. A module outside `<DIR>` keeps its real path
    /// (with a warning).
    #[arg(long, value_name = "DIR")]
    pub source_root: Option<PathBuf>,

    /// Absolute path that `--source-root` is mapped onto (also via
    /// `PERRY_SOURCE_ROOT_TARGET`; default `/`). `@entry` maps it onto the
    /// directory of the program's image at run time (an executable's
    /// directory, an agent dylib's), so no absolute path is baked.
    #[arg(long, value_name = "PATH")]
    pub source_root_target: Option<String>,

    /// Compiler-owned ancestry for recursive build-time macro expansion.
    #[arg(long, hide = true)]
    pub macro_import_stack: Vec<PathBuf>,

    /// Keep intermediate files (for debugging)
    #[arg(long)]
    pub keep_intermediates: bool,

    /// Print the HIR (for debugging)
    #[arg(long)]
    pub print_hir: bool,

    /// Write the JSON manifest of the program's `@tool` methods
    /// (`perry/tools`) to this path
    #[arg(long, value_name = "PATH")]
    pub emit_intents: Option<PathBuf>,

    /// Experimental: write each module's source into this directory with the
    /// types Perry proved (number, string, number[]) inserted as TypeScript
    /// annotations on their `let`/`const`/`var` declarations. Unproven
    /// bindings stay as written; `.js` modules are written as `.ts`.
    #[arg(long, value_name = "DIR")]
    pub emit_types: Option<PathBuf>,

    /// Format of the `--emit-intents` manifest
    #[arg(long, value_enum, default_value_t, value_name = "FORMAT")]
    pub intents_format: IntentsFormat,

    /// Don't link, just produce object file
    #[arg(long)]
    pub no_link: bool,

    /// #1680: skip the host `package.json` `perry.codegen` build-time
    /// steps (also via `PERRY_SKIP_CODEGEN=1`). Use for reproducible /
    /// sandboxed builds where codegen output is committed and re-running
    /// the generator is unnecessary or undesirable.
    #[arg(long)]
    pub no_codegen: bool,

    /// Enable WebAssembly host runtime so the produced binary can load .wasm
    /// modules at runtime via `WebAssembly.instantiate(bytes)`. Engine: wasmi
    /// (pure-Rust interpreter). Adds ~1MB to the binary. Issue #76.
    #[arg(long)]
    pub enable_wasm_runtime: bool,

    /// Target platform: ios-simulator, ios, visionos-simulator, visionos,
    /// android, android-x86_64, ios-widget, ios-widget-simulator, watchos-widget,
    /// watchos-widget-simulator, android-widget, wearos-tile, web, web-legacy
    /// (`web-runtime` and `wasm` still mean `web`), wasi (WASI 0.2; with
    /// `--wasi-preview 1` a preview 1 module; `wasip1` is a deprecated spelling
    /// of that), windows, windows-x86_64, windows-aarch64, linux (default: native host).
    /// See docs/src/cli/flags.md
    /// for the full target table.
    #[arg(long)]
    pub target: Option<String>,

    /// JavaScript host compatibility platform. `node` keeps the historical
    /// global surface; `bun` installs a stable `globalThis.Bun` namespace.
    #[arg(long, value_enum, default_value_t)]
    pub platform: JavaScriptPlatform,

    /// C library / linkage for Linux targets: `glibc` (default, dynamic) or
    /// `musl` (fully static). `--libc musl` upgrades a Linux target
    /// (`linux` / `linux-aarch64`, or the native-host default) to its musl
    /// variant, producing a binary with no glibc loader dependency that runs
    /// on AWS Lambda `provided.al2023`, scratch/distroless containers, Cloud
    /// Run, etc. Equivalent to passing `--target linux-musl`. Ignored for
    /// non-Linux targets. See #4826.
    #[arg(long)]
    pub libc: Option<String>,

    /// CPU baseline for the generated machine code (#6125). Unset, every
    /// build gets its target's fixed baseline, whatever machine it is built
    /// on: `x86-64-v3` on x86-64 Linux/macOS/Windows, `apple-m1` on Apple
    /// silicon macOS, the architecture's LLVM baseline elsewhere (armv8-a on
    /// aarch64 Linux). Accepts an LLVM CPU name (`x86-64-v2`, `x86-64-v4`,
    /// `znver4`, `apple-m2`, …), `native` (opt in to this machine's full
    /// instruction set: the binary then only runs on CPUs with every
    /// extension the build machine has, e.g. AVX-512), or `generic`/`off`
    /// (the architecture's LLVM baseline, x86-64 v1 on x86-64). Also settable
    /// via the `PERRY_TARGET_CPU` env var or perry.toml `[build] march`;
    /// `[build] native_tuning` `true`/`false` is shorthand for
    /// `native`/`generic`. Applies to app code; the runtime and stdlib
    /// archives are built at the target's default baseline.
    #[arg(long)]
    pub march: Option<String>,

    /// App bundle identifier (required for widget targets)
    #[arg(long)]
    pub app_bundle_id: Option<String>,

    /// Output type: executable (default), dylib (shared library plugin),
    /// staticlib (`.a` / `.lib` archive for embedding into a Rust/C/C++ host
    /// — see #1088), cdylib (a shared C library made of `"use native"`
    /// files only, without the runtime; it exports the functions of the
    /// entry file), or cstaticlib (the same C library as a static archive,
    /// `lib<name>.a`). dylib and staticlib both skip embedded-`main` emission
    /// and expose `perry_module_init`. Any other value is an error.
    #[arg(long, default_value = "executable", value_parser = ["executable", "dylib", "staticlib", "cdylib", "cstaticlib"])]
    pub output_type: String,

    /// A staticlib that its host may unload while the process runs (for
    /// example, linked into a plugin the host `dlclose`s). Function names and
    /// sources are then copied out of the image at startup. Without it a
    /// staticlib is a permanent image, read in place like an executable. A
    /// dylib is always unloadable.
    #[arg(long)]
    pub unloadable_image: bool,

    /// First class identity owned by this native image (paired with exclusive limit).
    #[arg(long)]
    pub native_class_id_start: Option<u32>,
    /// Explicit browser goal; emits typed eval/facts ABI V2 (native host libraries only).
    #[arg(long, value_enum)]
    pub native_browser_code_type: Option<NativeBrowserCodeType>,
    /// A host-surface-v1 manifest of a provider the link includes outside
    /// any native library (the target runtime's own, such as a browser
    /// renderer's DOM); repeatable. Whole-program facts read it (HOSTSURF
    /// 2.1) beside the `hostSurface` manifests of the linked native
    /// libraries.
    #[arg(long = "host-surface", value_name = "PATH")]
    pub host_surface: Vec<PathBuf>,
    /// Exclusive upper bound, below runtime-reserved identity bands.
    #[arg(long)]
    pub native_class_id_limit: Option<u32>,
    /// Publish successful allocation and emitted-artifact SHA-256 receipt.
    #[arg(long)]
    pub native_class_id_receipt: Option<PathBuf>,
    /// Native host libraries only: assign no static shape identities, so this
    /// image owns no program layout rows and bakes only runtime-catalog words.
    /// Several separately compiled images share one agent's dense layout rows;
    /// at most one of them (the application module) may own program rows.
    #[arg(long)]
    pub native_dynamic_layouts: bool,
    /// Application image: reserve this many static layout rows in its own row
    /// space for `--native-dynamic-layouts` images compiled later against it
    /// (default 0: the image's header is the ordinary one). Needs
    /// `--native-layout-bands`.
    #[arg(long, default_value_t = 0)]
    pub native_layout_worker_rows: u32,
    /// Of `--native-layout-worker-rows`, how many end the application's class
    /// family block (the rest end its row space); a worker's class layouts
    /// need family rows.
    #[arg(long, default_value_t = 0)]
    pub native_layout_worker_families: u32,
    /// The application image's row-space receipt. An image with
    /// `--native-layout-worker-rows` writes it; a `--native-dynamic-layouts`
    /// image reads it and takes its static layout rows from the reserved
    /// worker bands (a band it overflows is a compile error). Recompile the
    /// worker images after the application image.
    #[arg(long)]
    pub native_layout_bands: Option<PathBuf>,
    /// Native host libraries only: a precompiled Web Worker script. Every
    /// agent (thread) that evaluates this image gets its own module state
    /// (init guards, module globals, string pools), the lowering Perry uses
    /// for programs with Workers; several instances of one worker script run
    /// at once on different threads. Requires a browser Script with
    /// `--native-dynamic-layouts` (the worker shares its agent's layout plan
    /// with the page's application image).
    #[arg(long)]
    pub native_worker_image: bool,

    /// Bundle TypeScript extensions from directory.
    /// Scans subdirectories for package.json with openclaw.extensions entries
    /// and compiles them into the binary as static plugins.
    #[arg(long)]
    pub bundle_extensions: Option<PathBuf>,

    /// Embed static assets/files into the standalone executable (#5731).
    /// Accepts files, directories, or `**`/`*`-style glob patterns relative to
    /// the project root, e.g. `--embed "./dist/**" --embed ./logo.png`. The
    /// matched bytes are baked into the binary; at runtime they are readable
    /// via `import { embeddedFiles, readEmbedded } from "perry"` and through
    /// `node:fs` at their `$perryfs/<path>` virtual path. Merged with
    /// `perry.embed` (package.json) / `[compile] embed` (perry.toml). Repeatable.
    #[arg(long)]
    pub embed: Vec<String>,

    /// Package explicitly embedded files as Node SEA assets. Ordinary
    /// `--embed` builds do not activate the `node:sea` API.
    #[arg(long)]
    pub sea: bool,

    /// Map Bun standalone-executable virtual paths below `/$bunfs/root/` to
    /// an extracted filesystem tree. Static module edges resolve through the
    /// mapping, while referenced files are embedded under their original Bun
    /// paths so `node:fs` and `Bun.file()` keep working after relocation.
    #[arg(long, value_name = "DIR")]
    pub bunfs_root: Option<PathBuf>,

    /// Generate a deterministic TypeScript module that maps asset-relative
    /// names to Bun-compatible `{ type: "file" }` imports. The value is
    /// `<module-specifier>=<asset-directory>`; paths are relative to the
    /// nearest package.json/perry.toml project root. Repeatable.
    #[arg(long, value_name = "SPECIFIER=DIR")]
    pub asset_module: Vec<String>,

    /// Resolve a module to the given source file, the way a bundler
    /// plugin's onResolve hook maps a virtual module to a file
    /// (`<specifier>=<file>`) or its onLoad hook replaces a module's source
    /// (`<module-file>=<file>`, the module file written as a path starting
    /// with `./`, `../` or `/`; the replacement's imports resolve from the
    /// module file's location). Relative paths are taken from the nearest
    /// package.json/perry.toml project root. Repeatable.
    #[arg(long, value_name = "SPECIFIER=FILE")]
    pub module_alias: Vec<String>,

    /// Enable type checking via TypeScript's native compiler.
    /// Resolves cross-file types, interfaces, and generics for better optimization.
    /// Requires: npm install --save-dev typescript@7.1.2
    #[arg(long)]
    pub type_check: bool,

    /// Minify and obfuscate JavaScript output (name mangling + whitespace removal).
    /// `perry run web-legacy` enables it; no effect for --target web.
    #[arg(long)]
    pub minify: bool,

    /// The WASI preview `--target wasi` builds: `2` (default) is a WASI 0.2
    /// component, `1` a preview 1 core module.
    #[arg(long, value_name = "1|2", value_parser = ["1", "2"])]
    pub wasi_preview: Option<String>,

    /// Also write a Brotli copy (`<file>.br`, quality 11) of each file of a
    /// `--target web` page, for a host that serves precompressed files.
    /// Slow: seconds to tens of seconds per build.
    #[arg(long)]
    pub brotli: bool,

    /// Enable compile-time feature flags (comma-separated).
    /// Each feature becomes a `__feature_NAME__` constant (0 or 1) for dead-code elimination.
    /// Example: --features plugins,experimental
    #[arg(long)]
    pub features: Option<String>,

    /// Enable geisterhand in-process input fuzzer (debug/testing).
    /// Starts an HTTP server for programmatic UI interaction.
    #[arg(long)]
    pub enable_geisterhand: bool,

    /// Port for the geisterhand HTTP server (default: 7676).
    /// Implies --enable-geisterhand.
    #[arg(long)]
    pub geisterhand_port: Option<u16>,

    /// Backward-compat alias — auto-optimization is on by default and
    /// already does everything this flag would (and more). Setting it has
    /// no effect on the resulting binary; kept so existing scripts don't
    /// break.
    #[arg(long, hide = true)]
    pub minimal_stdlib: bool,

    /// Disable automatic build-profile optimization for the user binary.
    /// By default Perry inspects the project's imports and rebuilds
    /// perry-runtime + perry-stdlib with the smallest matching Cargo
    /// feature set, plus `panic = "abort"` when no `catch_unwind` callers
    /// are reachable (no `perry/ui`, `perry/thread`, `perry/plugin`, or
    /// geisterhand). The result is typically 30%+ smaller. Pass this flag
    /// to fall back to the prebuilt full stdlib + unwind runtime, e.g.
    /// when reproducing an old build or when the workspace source isn't
    /// available.
    #[arg(long)]
    pub no_auto_optimize: bool,

    /// Retain debug symbols in the output binary instead of stripping
    /// them for size. On Windows this adds `/DEBUG` to the lld-link
    /// invocation so a `.pdb` is emitted and `RUST_BACKTRACE` panics in
    /// the compiled app (including perry-runtime frames) symbolize to
    /// `file:line` — essential for diagnosing runtime crashes that are
    /// otherwise an unreadable wall of `<unknown>`. Also skips `/OPT:ICF`
    /// (identical-COMDAT folding) so distinct functions don't collapse
    /// to one symbol in the backtrace. Larger binary; off by default.
    ///
    /// On Linux/macOS (#1663) this now skips the final `strip` and emits
    /// `-g` DWARF, so a SIGSEGV in a compiled service backtraces to real
    /// `js_*`/user function names + `file:line` under lldb/gdb instead of
    /// `??`. Implemented by promoting the flag to the `PERRY_DEBUG_SYMBOLS`
    /// env var in the compile driver, which codegen, the object-cache key,
    /// and the strip step already honor.
    #[arg(long)]
    pub debug_symbols: bool,

    /// Check the memory of files that start with `"use native"` while the
    /// program runs: it stops at an index outside of an array, a use after
    /// `free`, a second `free`, a `null` used as an object and a value that
    /// does not fit its type, and lists what was never freed when it ends. For
    /// macOS and Linux. The program is slower and never reuses freed memory.
    #[arg(long)]
    pub native_debug: bool,

    /// Build the code of files that start with `"use native"` with a
    /// sanitizer of LLVM, which reports while the program runs: `thread`
    /// (ThreadSanitizer) reports two threads that use the same memory with
    /// nothing that orders them, `address` (AddressSanitizer) memory that is
    /// used after `free`, freed twice or outside of what was allocated. Only
    /// native code is watched. For programs on macOS and Linux; clang and its
    /// sanitizer libraries link the program. Not together with
    /// `--native-debug`.
    #[arg(long, value_name = "thread|address", value_parser = ["thread", "address"])]
    pub native_sanitize: Option<String>,

    /// Debug build: compile as fast as possible, at the cost of a slower
    /// program. Generated code is not optimized (LLVM `-O0`); the program
    /// behaves as in a normal build. `perry dev` builds this way. This is not
    /// `--debug-symbols`, which keeps symbols and line tables and changes no
    /// optimization; the two can be combined. Also `PERRY_DEBUG_BUILD=1` or
    /// `debug = true` in perry.toml `[build]`. An explicit
    /// `PERRY_LL_OPT_LEVEL` wins over all three.
    #[arg(long)]
    pub debug: bool,

    /// Write `<output>.size-report.md`: a per-crate/per-function size
    /// breakdown of the final linked binary, attributed from its own
    /// symbol table (real ELF sizes, or address-delta-within-section on
    /// Mach-O, which carries no symbol size) via `object` + demangled
    /// with `rustc-demangle`. Promotes to `PERRY_KEEP_SYMBOLS` (the same
    /// strip-skip knob `--debug-symbols` uses) so there is a symbol
    /// table to read; unlike `--debug-symbols` this does not also request
    /// `-g` DWARF, so the binary grows only by the symbol table, not by
    /// full debug info. Off by default; the report itself and the
    /// resulting unstripped binary are the tradeoff for asking.
    #[arg(long)]
    pub report_size: bool,

    /// Build a binary that records the order in which its compiled functions
    /// first run. Run it with `PERRY_FUNCTION_ORDER_OUT=<file>` set: each
    /// function's name is appended to that file the first time it executes
    /// (one name per line; delete the file before a fresh recording). Feed
    /// the file to `--function-order` for the real build. The instrumentation
    /// exists only in this build; normal builds carry none. For hot runtime
    /// and stdlib symbols on Linux, sample a symbol-preserving binary with
    /// scripts/record_function_order.py.
    #[arg(long, conflicts_with = "function_order")]
    pub record_function_order: bool,

    /// Lay out generated and runtime functions together in recorded order.
    /// Use a generated first-call recording or Linux perf hot-symbol recording
    /// (scripts/record_function_order.py). Unlisted functions keep the default
    /// optimization and remain available; unknown names are ignored.
    /// Linux links collect generated and Rust function sections into one
    /// 2 MiB-aligned hot prefix, backed by THP when enabled. Other ELF links
    /// use symbol ordering; Mach-O uses ld64's order file.
    #[arg(long, value_name = "FILE")]
    pub function_order: Option<PathBuf>,

    /// How much `Function.prototype.toString` source to keep in the binary
    /// (#10574). `full` (default) stores interned original source — nested
    /// functions share one module blob, so this is already the 18 MB
    /// duplication win, with byte-identical `fn.toString()`. `header` stores
    /// `function <name>(<params>) { /* source elided */ }` instead: enough
    /// for name extraction, Angular/Vue-style parameter-name DI, and
    /// `[native code]` probes, and drops the remaining unique function
    /// source (~6 MB on a tsc-sized bundle). Also `PERRY_FUNCTION_SOURCE`.
    /// Programs that parse function *bodies* (`new Function(fn.toString())`,
    /// `perry-threads` worker serialization) need `full`.
    #[arg(long, value_parser = ["full", "header"])]
    pub function_source: Option<String>,

    /// Disable the per-module object cache.
    /// By default Perry caches each module's object bytes keyed by a
    /// hash of the source plus every `CompileOptions` field that can
    /// affect codegen, so unchanged modules skip the LLVM pipeline on
    /// subsequent builds. Pass this flag (or set `PERRY_NO_CACHE=1`)
    /// to force a full recompile, e.g. to reproduce an issue or work
    /// around a suspected stale cache.
    #[arg(long)]
    pub no_cache: bool,

    /// Directory for Perry's on-disk caches (objects, build manifests,
    /// link manifests, audit.json). Defaults to
    /// `<project-root>/node_modules/.cache/perry` (the find-cache-dir
    /// convention used by babel-loader / eslint / etc.), so the cache is
    /// auto-ignored along with `node_modules/`. Also settable via the
    /// `PERRY_CACHE_DIR` env var, `[perry] cacheDir` in perry.toml, or
    /// `"perry": { "cacheDir": "<path>" }` in package.json; precedence is
    /// CLI flag > env > perry.toml > package.json. A relative path resolves
    /// against the project root. Useful for read-only project roots and
    /// per-machine CI caches; the object cache is machine-local (native
    /// `.o` bytes keyed by CPU/OS/toolchain), so avoid sharing one
    /// directory across heterogeneous build machines.
    #[arg(long)]
    pub cache_dir: Option<PathBuf>,

    /// Enable LLVM `reassoc` per-instruction fast-math flags on every
    /// f64 op. Off by default — Perry produces bit-exact f64 output with
    /// Node. With this flag, the optimizer is permitted to reassociate FP
    /// chains (e.g. `(a + b) + c → a + (b + c)`). It also implies
    /// `--fp-contract=fast` unless contraction is explicitly configured.
    /// Also settable via `PERRY_FAST_MATH=1` env var or
    /// `"perry": { "fastMath": true }` in package.json (CLI flag wins).
    /// See `docs/src/cli/fast-math.md` for the full behavior contract.
    #[arg(long)]
    pub fast_math: bool,

    /// How the whole-program analysis is used. `production` (the default):
    /// it runs within its work budget (`--facts-budget`, default none); past the budget the
    /// program is compiled without whole-program optimization (correct,
    /// slower) and the build still finishes. `off`: no whole-program
    /// analysis. `dev` runs without limits and stops at the first unknown value. See
    /// `docs/src/cli/whole-program-analysis.md`.
    #[arg(long, value_enum, value_name = "MODE")]
    pub facts: Option<FactsMode>,

    /// The whole-program analysis's work budget, in work units, or
    /// `unlimited` (the default for now). Counted in work, not seconds, so a build gives the same
    /// binary on every machine. Also `PERRY_FACTS_MAX_WORK` (0 = unlimited).
    #[arg(long, value_name = "UNITS|unlimited")]
    pub facts_budget: Option<String>,

    /// The memory the compiler may hold during the whole-program analysis, in
    /// gigabytes, or `unlimited`. Unset: half of the computer's memory, or of
    /// the container's. Past it the program is compiled without whole-program
    /// optimization (correct, slower). `--facts-budget unlimited` does not lift
    /// this limit. Also `PERRY_FACTS_MAX_MEMORY` (0 = unlimited).
    #[arg(long, value_name = "GB|unlimited")]
    pub facts_memory: Option<String>,

    /// With `--facts dev`: stop at the n-th value the analysis cannot know
    /// (default 1). Also `PERRY_FACTS_STOP_AT_UNKNOWN`.
    #[arg(long, value_name = "N", value_parser = clap::value_parser!(u64).range(1..), conflicts_with = "facts_list_unknown")]
    pub facts_stop_at: Option<u64>,

    /// With `--facts dev`: do not stop; list every value the analysis cannot
    /// know, in the order it met them. Also `PERRY_FACTS_UNKNOWN_SEEDS=1`.
    #[arg(long)]
    pub facts_list_unknown: bool,

    /// Turn off the prototype-pollution assumption (DECISIONS 217): by
    /// default perry assumes that a property write whose key is not the
    /// literal `__proto__` (`o[k] = v`, a for-in or `Object.assign` copy,
    /// `Reflect.set`) never has the key `"__proto__"`, and the program stops
    /// with an error when one does. With this flag such a write sets the
    /// prototype as in Node. Also settable via
    /// `PERRY_ALLOW_COMPUTED_PROTO_WRITES=1`.
    #[arg(long)]
    pub allow_computed_proto_writes: bool,

    /// Let a write whose key the compiler cannot read (`o[k] = v`, an
    /// `Object.assign` copy, `Object.defineProperty(o, k, d)`) replace a
    /// built-in static such as `Buffer.from` or a built-in global function, as
    /// in Node. By default such a write throws a TypeError, because calls of
    /// a built-in member the source never writes by name are compiled as
    /// direct calls; with this flag a program that has such writes calls
    /// those members through their current value. Also settable via
    /// `PERRY_ALLOW_COMPUTED_BUILTIN_WRITES=1`.
    #[arg(long)]
    pub allow_computed_builtin_writes: bool,

    /// Control floating-point contraction separately from broad fast-math.
    /// `off` preserves independent multiply/add rounding. `on` and `fast`
    /// emit LLVM `contract` on f64 ops so FMA-shaped code may fuse without
    /// also enabling reassociation. When omitted, `--fast-math` keeps its
    /// historical behavior by implying `fast`; otherwise the default is
    /// `off`.
    #[arg(long, value_parser = ["off", "on", "fast"])]
    pub fp_contract: Option<String>,

    /// Verify native-representation lowering records after codegen. Also
    /// settable via `PERRY_VERIFY_NATIVE_REGIONS=1`. Enables compiler
    /// invariant checks and disables the per-module object cache for this
    /// build so lowering always runs.
    #[arg(long)]
    pub verify_native_regions: bool,

    /// Disable native Buffer/Uint8Array direct-load/store lowering. Also
    /// settable via `PERRY_DISABLE_BUFFER_FAST_PATH=1`; useful for A/B
    /// benchmarking the helper fallback against the native fast path.
    #[arg(long)]
    pub disable_buffer_fast_path: bool,

    /// Emit a user-facing type-lowering evidence report for this build.
    /// The report aggregates native-representation artifacts into counts for
    /// boxed/materialized values, coercions, JSValueBits/native reps, direct
    /// field loads, dynamic fallbacks, scalar replacements, bounds evidence,
    /// and typed clone/fallback decisions. Implies native-region verification
    /// and disables build/object cache reuse so the report reflects this run.
    #[arg(long)]
    pub explain_lowering: bool,

    /// Replay advisory typed-feedback observations with exact freshness checks.
    #[arg(long)]
    pub typed_feedback_profile: Option<PathBuf>,

    /// Write a versioned site catalog to join with a runtime typed-feedback
    /// trace. Compile with PERRY_TYPED_FEEDBACK=1 to record runtime sites.
    #[arg(long)]
    pub typed_feedback_sites: Option<PathBuf>,

    /// #504 — emit `<binary>.attest.json` next to the compiled
    /// executable. The sidecar carries SHA-256 of the binary +
    /// provenance (perry version, git commit, build timestamp) so
    /// downstream users can verify a downloaded binary matches the
    /// source. Verify with `perry verify --attest <binary>`.
    /// Also settable via `PERRY_EMIT_ATTEST=1` env or
    /// `"perry": { "emitAttest": true }` in package.json.
    /// See `docs/src/cli/emit-attest.md`.
    #[arg(long)]
    pub emit_attest: bool,
    /// #506 — emit a kernel-enforced sandbox profile next to the
    /// compiled binary. macOS: `<binary>.sandbox` sandbox-exec
    /// profile derived from the build's reachable stdlib surface
    /// (deny `proc:exec` if `child_process` isn't imported, deny
    /// outbound network if `fetch`/`net` isn't, etc.). Linux + other
    /// platforms: documented as a follow-up.
    ///
    /// Also settable via `PERRY_EMIT_SANDBOX=1` env var or
    /// `"perry": { "emitSandbox": true }` in package.json.
    /// See `docs/src/cli/emit-sandbox.md`.
    #[arg(long)]
    pub emit_sandbox: bool,
    /// #496 — fail the build if any of the standard arbitrary-code-
    /// execution surfaces are reachable: `perry-jsruntime` (QuickJS)
    /// is in the graph, any `perry.nativeLibrary` archive is
    /// referenced, or any source module reaches `child_process.*`.
    /// Most apps need none of these; lockdown is a one-line opt-in
    /// to "this app is provably free of arbitrary-code-execution
    /// vectors." Also settable via `PERRY_LOCKDOWN=1` env var or
    /// `"perry": { "lockdown": true }` in package.json.
    /// See `docs/src/cli/lockdown.md`.
    #[arg(long)]
    pub lockdown: bool,

    /// #5206 — strict-eval mode. Fail the build at compile time if any
    /// `eval(...)` or `new Function(<dynamic body>)` site has a runtime-
    /// unknown body (the historical behavior). By default such a site is
    /// instead compiled to a value that throws a descriptive `Error` only if
    /// reached, and a notice listing the degraded sites is printed at the end
    /// of the build. Also settable via `"perry": { "eval": "error" }` /
    /// `"perry": { "strict": true }` in package.json or perry.toml.
    /// `PERRY_ALLOW_EVAL=1` forces this off.
    #[arg(long)]
    pub strict_eval: bool,

    /// #5230 — strict dynamic-import mode. Fail the build at compile time if a
    /// dynamic `import(...)` has a runtime-computed (non-resolvable) specifier
    /// (the historical behavior). By default such a site is instead compiled to
    /// a rejected `Promise` that throws a descriptive `Error` only if reached,
    /// and is listed in the same end-of-build notice as deferred eval sites.
    /// Also settable via `"perry": { "dynamicImport": "error" }`; the broad
    /// `"perry": { "strict": true }` covers it too. `PERRY_ALLOW_EVAL=1` forces
    /// this off.
    #[arg(long)]
    pub strict_dynamic_import: bool,

    /// #5245 — strict-unimplemented mode. Fail the build at compile time if any
    /// recognized-but-unimplemented node/stdlib API is referenced (the
    /// `#463` behavior). By default such a reference is instead
    /// compiled to a value that throws a descriptive `Error` only if reached
    /// (so a `try/catch`-guarded probe — e.g. `safer-buffer`'s
    /// `process.binding('buffer')` — does not block the build), and is listed
    /// in the same end-of-build notice as deferred eval / dynamic-import sites.
    /// Also settable via the broad `"perry": { "strict": true }` in
    /// package.json or perry.toml. `PERRY_ALLOW_UNIMPLEMENTED=1` forces this off.
    #[arg(long)]
    pub strict_unimplemented: bool,

    /// Minimum Windows version the compiled executable must run on.
    /// Accepted values: `7`, `8`, `10` (default `10`). Ignored on every
    /// non-Windows target.
    ///
    /// `10` (default) preserves current behavior — the linker picks its
    /// default subsystem version (Win8+).
    ///
    /// `7` emits the linker subsystem suffix `,5.1` (e.g.
    /// `/SUBSYSTEM:WINDOWS,5.1`) so the PE marks itself Win7-compatible.
    /// Perry's UI runtime falls back through the DPI API tiers
    /// (Win10 → Win8.1 → Vista) at startup via lazy GetProcAddress.
    /// Caveats: programs that import any `.js` module pull V8/deno_core,
    /// which is unconditionally Win10+; cosmetic effects like dark
    /// titlebars and rounded corners silently no-op on Win7. See
    /// `docs/src/platforms/windows-7.md` for the full story (issue #303).
    ///
    /// `8` emits `,6.02` — useful when a deployment baseline is Win8/10
    /// without needing Win7.
    #[arg(long, default_value = "10")]
    pub min_windows_version: String,

    /// Windows PE subsystem for `--target windows` builds. One of `auto`
    /// (default), `console`, `windows`. Ignored on every non-Windows target.
    ///
    /// `auto` keeps the import-driven heuristic: a program that imports
    /// `perry/ui` links as `/SUBSYSTEM:WINDOWS` (GUI), everything else links
    /// as `/SUBSYSTEM:CONSOLE` so `console.log` reaches the terminal (the
    /// issue #120 regression guard).
    ///
    /// `windows` forces `/SUBSYSTEM:WINDOWS` — the right choice for a GUI
    /// app that renders its own window (e.g. a Bloom Engine game) but does
    /// not import `perry/ui`. Without it Windows allocates a console window
    /// alongside the game on launch.
    ///
    /// `console` forces `/SUBSYSTEM:CONSOLE` even for UI programs.
    ///
    /// Precedence: this flag wins when set to `console`/`windows`; left at
    /// `auto` it falls back to `perry.toml [windows] subsystem`, then to the
    /// import heuristic. The perry.toml fallback is what survives the
    /// `perry publish` worker round-trip (the dev shell's flags don't
    /// transfer, but perry.toml is uploaded with `--project`).
    #[arg(long, default_value = "auto")]
    pub windows_subsystem: String,

    /// HarmonyOS HAP signing: path to the .p12 keystore file. Falls
    /// through CLI flag → `PERRY_HARMONYOS_P12` env var → saved config
    /// (`~/.perry/config.toml`, populated by `perry setup harmonyos`).
    /// Phase 2 v7: lets CI/scripted deploys point at a keystore without
    /// shell config. Only consulted on `--target harmonyos`.
    #[arg(long)]
    pub p12_keystore: Option<PathBuf>,

    /// HarmonyOS HAP signing: keystore password. Same fallback chain as
    /// `--p12-keystore`. Phase 2 v7. Prefer this over the env var when
    /// scripting against multiple keystores in one CI job — env vars are
    /// process-global, the flag is per-invocation.
    #[arg(long)]
    pub p12_password: Option<String>,

    /// HarmonyOS HAP signing: app cert chain (.cer / .pem). Falls through
    /// CLI flag → `PERRY_HARMONYOS_CERT` env var → saved config. Phase 2
    /// v7. Distinct from the provisioning profile (`--harmonyos-profile`).
    #[arg(long)]
    pub harmonyos_cert: Option<PathBuf>,

    /// HarmonyOS HAP signing: signed provisioning profile (.p7b). Falls
    /// through CLI flag → `PERRY_HARMONYOS_PROFILE` env var → saved
    /// config. Phase 2 v7.
    #[arg(long)]
    pub harmonyos_profile: Option<PathBuf>,

    /// HarmonyOS HAP signing: keystore alias (defaults to `debugKey`,
    /// matching DevEco's auto-generated debug certs). Falls through CLI
    /// flag → `PERRY_HARMONYOS_KEY_ALIAS` env var → saved config →
    /// `debugKey`. Phase 2 v7.
    #[arg(long)]
    pub harmonyos_key_alias: Option<String>,

    /// Widget targets (`ios-widget`, `ios-widget-simulator`, `watchos-widget`,
    /// `watchos-widget-simulator`): skip auto-invoking `swiftc` and emit only
    /// the SwiftUI source + Info.plist. The build instructions are printed so
    /// a downstream pipeline (Xcode project, custom xcodebuild script) can
    /// pick them up. By default Perry drives swiftc itself and produces a
    /// built `WidgetExtension.appex` directory next to the sources.
    #[arg(long)]
    pub skip_swift_build: bool,

    /// Dump the program's intermediate representation at one or more
    /// pipeline stages, for debugging "compiled to the wrong thing"
    /// bugs. Comma-separated stage list:
    ///
    ///   - `hir`  — post-transform HIR (same data as `--print-hir`,
    ///              but honors `--focus`)
    ///   - `llvm` — per-module LLVM IR `.ll` files (wires up the
    ///              `PERRY_SAVE_LL` / `PERRY_LLVM_KEEP_IR` knobs so you
    ///              don't have to remember the env vars). Written to
    ///              `.perry-trace/llvm/`.
    ///   - `all`  — every stage above
    ///
    /// Example: `perry compile foo.ts --trace hir,llvm --focus parseRow`
    /// localizes which stage corrupted `parseRow` without scrolling a
    /// 10k-line full dump.
    #[arg(long, value_name = "STAGES")]
    pub trace: Option<String>,

    /// Restrict `--trace hir` output to functions, class methods, and
    /// classes whose name contains this substring (case-sensitive).
    /// Suppresses the imports/exports/init noise so a single function's
    /// lowered body is ~40 lines instead of buried in the full module
    /// dump. No effect unless `--trace hir` (or `--print-hir`) is set.
    #[arg(long, value_name = "NAME")]
    pub focus: Option<String>,

    /// Report which values Perry could NOT statically type, why, and whether
    /// you can do anything about it (#6952) — the representation-selection
    /// analogue of LLVM's `-Rpass-missed` remarks.
    ///
    /// Perry's speed comes from proving static types and selecting unboxed
    /// representations; when a proof fails the value stays NaN-boxed and the
    /// fast paths silently do not fire. This prints, per value: its position
    /// (local / param / return / allocation site), the representation it got,
    /// the collector rule that denied it, an actionability tier, and a static
    /// hotness proxy. Named locals include their declaration file, line,
    /// column, and source snippet. Wins are reported too, so you can see the
    /// ratio.
    ///
    /// `--opt-report` prints human-readable text; `--opt-report=json` emits a
    /// stable schema for tooling (CI can diff two builds to catch a silent
    /// representation regression). Also settable via `PERRY_OPT_REPORT=1`.
    ///
    /// Observational only — emitted code is byte-identical with the flag on
    /// and off. It does disable build/object cache reuse for its own run, so
    /// that codegen actually executes and has something to report.
    #[arg(long, value_enum, num_args = 0..=1, default_missing_value = "text")]
    pub opt_report: Option<OptReportFormat>,

    /// Report native-stack GC root pressure for the stack-map/statepoint
    /// research backends. Shows calls with live roots, audited calls that
    /// cannot collect, statepoint relocation counts, plain stack-map
    /// fallbacks, and the live-root-width distribution.
    ///
    /// Available on supported native statepoint targets.
    /// `--statepoint-report=json` emits a stable machine-readable schema.
    /// Observational only; cache reuse is disabled for the reporting run so
    /// codegen executes and produces records.
    #[arg(long, value_enum, num_args = 0..=1, default_missing_value = "text")]
    pub statepoint_report: Option<StatepointReportFormat>,

    /// The global `--quiet`: silences the compile warnings that honour it.
    #[arg(skip)]
    pub quiet: bool,
}

/// Output format for `--opt-report`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum OptReportFormat {
    /// Human-readable, ranked, grouped by actionability tier.
    Text,
    /// Stable JSON schema for tooling.
    Json,
}

/// Output format for `--statepoint-report`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum StatepointReportFormat {
    /// Human-readable root-pressure summary and ranked callees.
    Text,
    /// Stable JSON schema for tooling.
    Json,
}

/// Information about a JavaScript module that will be interpreted at runtime
#[derive(Debug, Clone, PartialEq)]
pub struct JsModule {
    /// Absolute path to the JS file
    pub path: PathBuf,
    /// Source code of the JS module
    pub source: String,
    /// Module specifier used in imports (e.g., "lodash", "./utils.js")
    // #854: descriptive field on the JsModule record; not read on the
    // current V8-free path but kept for the module-graph contract.
    #[allow(dead_code)]
    pub specifier: String,
}

/// #1680 (Phase 2 of #1677): one build-time codegen step from the host
/// `package.json` `perry.codegen` array. Declared as either a bare command
/// string or `{ "command": "...", "label": "..." }`.
#[derive(Debug, Clone)]
pub struct CodegenStep {
    /// Optional human-readable label shown in build output.
    pub label: Option<String>,
    /// The shell command to run before compilation (via `sh -c`).
    pub command: String,
}

/// One virtual generated module produced by `--asset-module` before graph
/// collection. The source lives in Perry's cache; its imported assets retain
/// their original source paths and stable packaged handles.
#[derive(Debug, Clone)]
pub struct GeneratedAssetModule {
    pub source_path: PathBuf,
    pub logical_path: PathBuf,
    pub asset_root: PathBuf,
    pub assets: Vec<(String, PathBuf)>,
}

/// Compilation context tracking all modules
pub struct CompilationContext {
    /// This compilation executed build-time code with external inputs.
    pub(crate) has_build_time_execution: bool,
    /// The whole-program analysis was left out at its memory limit
    /// (`facts_memory`): with more memory the same build is another one.
    pub(crate) analysis_out_of_memory: bool,
    /// Active importing modules, forwarded to native macro compiler children.
    pub(crate) macro_import_stack: Vec<PathBuf>,
    /// Native TypeScript modules to compile
    pub native_modules: perry_hir::ModuleMap,
    /// Files that start with `"use native"`, for `native_files`.
    pub(crate) native_files: super::native_files::NativeFiles,
    pub(crate) reexport_pruner: super::collect_modules::reexport_prune::ReexportPruner,
    /// The inline candidates of `native_modules` during a module walk.
    pub(crate) inline_pool: super::collect_modules::inline_pool::InlinePool,
    /// Some module of the program uses worker_threads (imports it, names it in
    /// a string literal, or constructs a Worker). Gates worker entries named
    /// by URL literals (`collect_modules/worker_url.rs`).
    pub(crate) uses_worker_threads: bool,
    pub(crate) uses_thread_codec: bool,
    pub(crate) uses_date: bool,
    pub(crate) uses_perf_hooks: bool,
    /// Some module calls `performance.now()` on the global with no arguments
    /// (`perry_hir::folded_call::global_performance_now`). Alone it needs only
    /// the clock; `uses_perf_hooks` records every other `performance` use.
    pub(crate) uses_performance_now: bool,
    pub(crate) uses_os: bool,
    /// Some module can hold a stdio stream as a value (K-B1
    /// R-STDIO-VALUE-REACH, `perry_hir::stdio_reach`): the static half of
    /// `optimized_libs::links_process_stdio`.
    pub(crate) reaches_process_stdio: bool,
    pub(crate) uses_messaging: bool,
    pub(crate) uses_event_target: bool,
    /// The program may read `navigator` / `Navigator` (named, or through an
    /// escaped global object): `Navigator.prototype` gets its getters.
    pub(crate) uses_navigator: bool,
    /// A module declares a `@tool` method.
    pub(crate) declares_tools: bool,
    /// The Swift App Intents of an app bundle built from a program with tools.
    pub(crate) app_intents_swift: Option<String>,
    pub(crate) uses_typedarray: bool,
    /// An import of anything but local files and `perry/ui` can hand the
    /// program values whose kind its source never names.
    pub(crate) has_opaque_imports: bool,
    /// The source names `Promise` or has an `async` form, `await` or `import()`.
    pub(crate) uses_promises: bool,
    /// The source can obtain an iterator object: a generator, or a member or
    /// global that returns one.
    pub(crate) uses_iterators: bool,
    /// The source names a `String.prototype` method that a dynamic receiver
    /// can reach, or reflects on a prototype.
    pub(crate) uses_string_methods: bool,
    /// The source names a `Map`, `Set` or weak collection.
    pub(crate) uses_collections: bool,
    /// `Object` can be reached as a value, so its statics can be read from it.
    pub(crate) uses_object_statics: bool,
    /// `new URL("<script>", import.meta.url)` targets not yet accepted.
    pub(crate) worker_url_candidates: Vec<super::collect_modules::worker_url::WorkerUrlCandidate>,
    /// Accepted URL-literal targets, linked once collection ends.
    pub(crate) worker_url_accepted: Vec<super::collect_modules::worker_url::WorkerUrlCandidate>,
    /// Worker entries named by URL literals, as (path as the program spells
    /// it, canonical path). The driver adds them to the worker entry table.
    pub(crate) worker_url_entries: Vec<(PathBuf, PathBuf)>,
    /// JavaScript modules to interpret via V8
    pub js_modules: BTreeMap<String, JsModule>,
    /// Declaration sidecars discovered for resolved implementation files.
    ///
    /// Keyed by the canonical implementation path (`dist/index.js`); value is
    /// the declaration file advertised by package metadata or an adjacent
    /// sidecar (`dist/index.d.ts`). These are graph metadata, not executable
    /// modules.
    pub declaration_sidecars: BTreeMap<PathBuf, PathBuf>,
    /// Mapping from import specifiers to resolved paths
    // #854: populated import-graph metadata on the compilation context;
    // not read on the current path but part of the context contract.
    #[allow(dead_code)]
    pub import_map: BTreeMap<String, PathBuf>,
    /// Whether the WebAssembly host runtime is needed (codegen detected
    /// `WebAssembly.*` usage OR the user passed `--enable-wasm-runtime`).
    /// Issue #76.
    pub needs_wasm_runtime: bool,
    /// Whether this build exposes Perry's Bun compatibility namespace as the
    /// real `Bun` / `globalThis.Bun` global. Off by default.
    pub bun_platform: bool,
    pub native_browser_code_type: Option<perry_hir::BrowserCodeType>,
    /// Whether perry/ui module is imported (needs UI library linking).
    /// On the harmonyos target this is forced back to false after the
    /// destructive Phase-2 ArkUI harvest (see `harmonyos_index_ets`) — UI
    /// is rendered declaratively from the emitted `.ets`, not via FFIs.
    pub needs_ui: bool,
    /// Only a complete web HIR proof may discharge UI as a pattern producer.
    pub(crate) web_dom_is_closed: bool,
    /// `--target web` program that calls a `declare function`.
    #[cfg_attr(not(feature = "target-wasi"), allow(dead_code))]
    pub(crate) web_ffi: bool,
    /// HarmonyOS Phase 2: ArkUI source harvested from the entry module's
    /// `App({body: ...})` call by `perry-codegen-arkts::emit_index_ets`.
    /// `Some(...)` means the link path can skip the perry-ui-* lib (UI
    /// is in the .ets, not the .so) and the post-link writer should drop
    /// this content into `<output_dir>/ets/pages/Index.ets`. `None` means
    /// the program uses no UI; falls through to the blank EntryAbility.
    pub harmonyos_index_ets: Option<String>,
    /// Whether perry/plugin module is imported (needs -rdynamic for symbol export)
    pub needs_plugins: bool,
    /// Whether perry-stdlib is needed (heavy native modules like fastify, mysql2, etc.)
    pub needs_stdlib: bool,
    /// Project root (where we start looking for node_modules)
    pub project_root: PathBuf,
    /// Root for cache artifacts. Usually the package/config root or current
    /// working directory; kept separate from `project_root` so legacy
    /// module-prefix behavior does not force caches under `src/`. This is the
    /// base the cache directory resolves against, NOT the cache directory
    /// itself — read `cache_dir` for where bytes actually land.
    pub cache_root: PathBuf,
    /// Resolved on-disk cache directory for this build, computed once via
    /// `resolve_cache_dir`. Every on-disk cache (objects, audit.json, build,
    /// link, sandbox profiles) lives directly under this dir; `--trace`
    /// dumps are written separately under `.perry-trace/` (see that flag).
    /// Precedence: `--cache-dir` → `PERRY_CACHE_DIR` → perry.toml
    /// `[perry] cacheDir` → package.json `perry.cacheDir` → default
    /// `<cache_root>/node_modules/.cache/perry`.
    pub cache_dir: PathBuf,
    /// External native libraries discovered from package dependencies
    pub native_libraries: Vec<NativeLibraryManifest>,
    /// Exact host-owned package names permitted to execute prebuilt Node-API
    /// addons. Unlike the older compile/native-library policy lists this set
    /// deliberately has no wildcard syntax.
    pub native_addon_packages: BTreeSet<String>,
    /// The wasm32 archives of `perry.nativeAddons` packages whose addons a
    /// WASI program links statically: package name -> addon entry (the
    /// `.node` path inside the package) -> archives.
    pub native_addon_wasm: BTreeMap<String, BTreeMap<String, Vec<PathBuf>>>,
    /// Approved `.node` entries reached by the compile graph, keyed by their
    /// relocatable package-relative logical id.
    pub native_addons: BTreeMap<String, NativeAddonModule>,
    /// Exact project-relative `.node` paths authorized by the host manifest,
    /// keyed by canonical source path. The value is the portable declared path
    /// used to derive the sidecar logical id; unlike `native_addon_packages`,
    /// these entries never confer trust on an npm package or a containing
    /// directory.
    pub native_addon_paths: BTreeMap<PathBuf, String>,
    /// Package aliases: maps npm package name → replacement package name (from perry.packageAliases)
    pub package_aliases: HashMap<String, String>,
    /// Host override or per-module tsconfig/package selection of universal JSX.
    pub solid_jsx: super::solid_config::JsxMode,
    /// The whole graph shares Solid's client instance, including dependency code.
    pub solid_client: bool,
    /// A nested JSX package discovered after resolution started needs a new walk.
    pub solid_client_recollect: bool,
    /// Packages to compile natively instead of routing to V8 (from perry.compilePackages)
    pub compile_packages: HashSet<String>,
    /// The wildcards `compile_packages` was expanded from.
    pub package_wildcard: Option<super::package_wildcard::PackageWildcard>,
    /// Node native-addon packages omitted from wildcard/automatic whole-package
    /// AOT routing. A statically imported pure JS/TS subpath may still be
    /// promoted file-by-file; reaching an actual `.node` binary remains a hard
    /// error, while exact `compilePackages` opt-ins keep the package-level
    /// diagnostic.
    pub auto_skipped_node_addon_packages: HashSet<String>,
    /// JavaScript package entry files reached through a statically resolved
    /// import edge. Perry has no runtime JavaScript engine, so these exact
    /// graph members must re-enter the native AOT collector even when their
    /// containing package was not opted into wholesale via `compilePackages`.
    pub aot_discovered_modules: HashSet<PathBuf>,
    /// #5731 — assets to embed into the standalone executable, as
    /// `(embed-relative name, absolute source path)` pairs. Populated by
    /// merging the `--embed` flag with `perry.embed` / `[compile] embed` and
    /// expanding globs/directories. The embed-relative name (e.g.
    /// `dist/index.html`) is the runtime registry key and `$perryfs/` virtual
    /// path suffix.
    // #5731 embed-assets context contract; pub field populated on the embed path, not read here
    pub embedded_assets: Vec<(String, PathBuf)>,
    /// Canonical extracted root mounted at Bun's `/$bunfs/root/` virtual path.
    /// Set only by the compile CLI's `--bunfs-root` option.
    pub bunfs_root: Option<PathBuf>,
    /// Canonical paths whose import attributes explicitly requested Bun's
    /// `{ type: "file" }` loader. Kept separate from `embedded_assets` because
    /// automatic wasm imports also register bytes there but must still lower
    /// their executable adapter on a later metadata pass.
    pub file_loader_asset_paths: HashSet<PathBuf>,
    /// Canonical paths a static import read with `{ type: "text" }`. Such a
    /// file becomes a text module (default export = its contents) whatever
    /// its extension, as with Bun (`import s from "./Dockerfile" with
    /// { type: "text" }`).
    pub text_loader_asset_paths: HashSet<PathBuf>,
    /// Stable `$perryfs` names chosen for generated asset-module members.
    /// These are keyed by canonical source path so the ordinary file-loader
    /// collection path can reuse them without knowing how the import arose.
    pub file_loader_asset_names: HashMap<PathBuf, String>,
    /// Bare module specifier -> generated source and provenance.
    pub generated_asset_modules: BTreeMap<String, GeneratedAssetModule>,
    /// `--module-alias` specifier -> canonical source file.
    pub module_aliases: BTreeMap<String, PathBuf>,
    /// `--module-alias` module file -> canonical replacement file. The
    /// replacement's own imports resolve from the module file it replaces.
    pub module_file_aliases: BTreeMap<PathBuf, PathBuf>,
    /// Module path -> symbol prefix, for the modules whose sanitized names
    /// collide (`google-vertex-chat.ts` and `google-vertex/chat.ts`); see
    /// `module_prefixes::disambiguate`.
    pub module_prefix_overrides: HashMap<String, String>,
    /// #1681 (Phase 3 of #1677): true when this is the build-time capture
    /// stage (the `current_exe` subprocess), so `precompile(EXPR)` sites
    /// emit their build-time value instead of substituting. Re-installed on
    /// the lowering thread before each `lower_module_full` (rayon-safe),
    /// like the `#665`/`#503` thread-locals.
    pub precompile_capture: bool,
    /// #1681: captured build-time `precompile` results, keyed by
    /// `(source_file, span.lo)`, installed by the main compile after the
    /// capture stage and re-installed on the lowering thread per module.
    pub precompile_results: HashMap<(String, u32), String>,
    /// Resolved `--fast-math` setting for this build. Default false.
    /// Sources, last wins: `perry.fastMath` in package.json → env var
    /// `PERRY_FAST_MATH=1` → CLI `--fast-math`. Drives the per-instruction
    /// LLVM `reassoc` FMF emission in `perry-codegen` and is hashed into
    /// the per-module object cache key so toggling it invalidates cached
    /// `.o` bytes.
    pub fast_math: bool,
    /// Resolved `--fp-contract=off|on|fast` setting for this build.
    /// Package/env/CLI explicit values win over the `--fast-math` implied
    /// default, allowing `--fast-math --fp-contract=off` to keep
    /// reassociation while disabling FMA contraction.
    pub fp_contract_mode: perry_codegen::FpContractMode,
    /// App metadata backing `perry/system` compile-time introspection APIs
    /// (`getAppVersion`/`getAppBuildNumber`/`getBundleId`). Resolved once
    /// from `perry.toml` + CLI overrides and reused by every codegen
    /// backend so native, JS and arkts agree byte-for-byte.
    pub app_metadata: perry_codegen::AppMetadata,
    /// Canonical roots of every resolved compile-package instance. A sorted
    /// set keeps cache/native-addon classification deterministic while allowing
    /// nested installations of the same package name to remain distinct.
    pub compile_package_dirs: BTreeSet<PathBuf>,
    /// Compile package roots already checked for unsupported Node native addon markers.
    pub checked_compile_package_native_addon_roots: HashSet<PathBuf>,
    /// Canonical roots of `perry.nativeAddons` packages the walk entered. A
    /// platform payload is approved through the wrapper copy that loads it,
    /// which an isolated store (pnpm) keeps outside the payload's ancestors.
    pub native_addon_wrapper_roots: BTreeSet<PathBuf>,
    /// Names importers ask of a CommonJS module whose `module.exports` is
    /// assigned a value its source does not spell out (a UMD `factory(…)`,
    /// an identifier, …), keyed by the module's canonical path. The wrap
    /// exports each as a snapshot of the `module.exports` property, as Bun
    /// and bundlers bind them. A program-wide fact: found after the first
    /// walk, applied by the second.
    pub cjs_demanded_exports: BTreeMap<PathBuf, BTreeSet<String>>,
    /// The CommonJS closed-world bit of the first walk's program
    /// (`perry_hir::program_is_cjs_closed`), given to the second walk's wrap:
    /// in a closed program every eligible wrapped module is emitted flat (its
    /// body at module scope, no factory; rule R-CJS-FLAT). `settle` checks
    /// that the program lowered from those sources is closed too.
    pub cjs_wrap_closed: bool,
    /// #1680 (Phase 2 of #1677): build-time codegen steps declared in the
    /// host `package.json` `perry.codegen`. Each is a shell command run
    /// (in `codegen_dir`) before module collection, so a codegen library
    /// with an eval-free build-time output (`ajv/standalone`, `prisma
    /// generate`, `drizzle-kit introspect`, …) emits native-compilable
    /// source the normal compile path then picks up — no runtime eval. Read
    /// only from the host package.json (never a dependency's), same trust
    /// boundary as `perry.compilePackages`.
    pub codegen_steps: Vec<CodegenStep>,
    /// Working directory for `codegen_steps` — the directory of the host
    /// `package.json` they were declared in (relative script paths resolve
    /// against it). `None` when no host package.json was found.
    pub codegen_dir: Option<PathBuf>,
    /// Optional TypeScript checker client (when --type-check is enabled)
    pub type_checker: Option<crate::commands::typecheck::TsGoClient>,
    /// Cache for resolve_import results: (import_source, importer_dir) -> Option<(resolved_path, kind)>
    pub resolve_cache: HashMap<(String, PathBuf), Option<(PathBuf, ModuleKind)>>,
    /// Cache for find_node_modules results: start_dir -> Option<node_modules_dir>
    // #854: resolver cache field on the compilation context; not read on the
    // current path but kept as part of the context contract.
    #[allow(dead_code)]
    pub node_modules_cache: HashMap<PathBuf, Option<PathBuf>>,
    /// Whether geisterhand (in-process input fuzzer) is enabled
    pub needs_geisterhand: bool,
    /// Port for geisterhand HTTP server (default 7676)
    pub geisterhand_port: u16,
    /// Set of native module specifiers actually imported by this project
    /// (e.g. "mysql2", "fastify", "ws"). Used by `--minimal-stdlib` to
    /// compute the smallest perry-stdlib feature set that satisfies them.
    pub native_module_imports: BTreeSet<String>,
    /// Which library serves each well-known native module in this compile
    /// (`optimized_libs::native_routing`). Codegen and the linker both read
    /// this one decision.
    pub native_routing: perry_codegen::NativeRouting,
    /// Whether a dynamic import can resolve to a JavaScript `data:` URL.
    /// The runtime evaluates these modules through the dyn-eval interpreter,
    /// so auto-optimized archives must retain that otherwise optional feature.
    pub uses_data_url_dynamic_import: bool,
    /// Import options can select a runtime TOML loader without a Bun import.
    pub uses_dynamic_import_options: bool,
    /// Whether any TS module calls global `fetch()` (which routes to
    /// reqwest in perry-stdlib's http-client feature).
    pub uses_fetch: bool,
    /// Whether any TS module uses `crypto.randomBytes` / `randomUUID` /
    /// `sha256` / `md5` as Perry builtins (without `import crypto`).
    /// These lower to `Expr::CryptoRandomBytes`/`CryptoRandomUUID`/
    /// `CryptoSha256`/`CryptoMd5` which dispatch to runtime symbols that
    /// live behind the perry-stdlib `crypto` feature.
    pub uses_crypto_builtins: bool,
    /// Some module may read `crypto` off the global object, and some module
    /// names a member of it that perry-stdlib implements (`subtle`,
    /// `randomUUID`). Both together set `uses_crypto_builtins`.
    pub reads_global_object_crypto: bool,
    pub names_crypto_library_member: bool,
    /// The program may reach the global `crypto` object by name
    /// (`collect_modules/feature_detect/crypto_names.rs`) or register a loader
    /// hook / resolve a builtin by a run-time name. With the compiled objects'
    /// `node:crypto` namespace installs it decides whether the installer names
    /// perry-stdlib's crypto install (`link_stage/runtime_installs.rs`).
    pub crypto_names_open: bool,
    /// Whether any TS module references a `node:zlib` Brotli API token
    /// (`brotliCompressSync`, `createBrotliDecompress`, `BROTLI_*`
    /// constants, …). Adds `compression-brotli` on top of the
    /// `compression-gzip` base a `node:zlib` import selects, so gzip-only
    /// programs never link the Brotli tables (stdlib cherry-pick).
    pub uses_zlib_brotli: bool,
    /// Same as `uses_zlib_brotli`, for the zstd codec family
    /// (`zstdCompressSync`, `createZstdCompress`, `ZSTD_*`, …) →
    /// `compression-zstd` (the bundled zstd C library).
    pub uses_zlib_zstd: bool,
    /// Whether any TS module references the WHATWG `CompressionStream` or
    /// `DecompressionStream` global. Adds `streams-brotli` on top of
    /// `bundled-streams`, so a program that pulls in streams only for
    /// `fetch`'s `response.body` never links the Brotli encoder. Keyed on
    /// the constructor rather than the literal "brotli": the format is a
    /// runtime string (`new CompressionStream(fmt)`), so a literal match
    /// would miss a format read from a variable or `process.argv`.
    pub uses_web_compression_stream: bool,
    /// Whether any TS module needs the regular-expression engine — a regex
    /// literal / `RegExp`, a regex-coercing string method (`.match` /
    /// `.matchAll` / `.search`), or a glob API (`path.matchesGlob` /
    /// `fs.glob*`, which compile a glob to a regex internally). When false,
    /// the auto-optimize build leaves `perry-runtime/regex-engine` off and the
    /// ~1.2 MB `regex`/`fancy-regex` machinery never links. The RegExp object's
    /// identity/display layer stays compiled, so non-regex programs still
    /// format/compare values correctly.
    pub uses_regex: bool,
    /// A regex producer can query Unicode property membership.
    pub uses_regex_unicode: bool,
    /// Whether any TS module uses the TC39 `Temporal.*` API. Gates
    /// `perry-runtime/temporal` (the `temporal_rs` engine + its transitive
    /// tz/calendar deps, ~580 KB). Independent of JS `Date`, which has its own
    /// implementation — so a program using `Date` but never `Temporal.*` links
    /// none of this.
    pub uses_temporal: bool,
    /// Whether codegen routes any construction to the native `EventEmitter`
    /// (a `new EventEmitter()` / `EventEmitterAsyncResource`, regardless of
    /// where the binding was imported from — e.g. `eventemitter3`'s default
    /// export, whose local name is `EventEmitter`). Such a program is treated
    /// as importing `node:events`, so its module helpers are linked (#5140).
    pub uses_event_emitter: bool,
    /// Whether any TS module uses a WHATWG URL API (`new URL`, the hostname
    /// setter, `url.domainToASCII/Unicode`, legacy `url.resolve`,
    /// `URLSearchParams`, `URLPattern`). Gates `perry-runtime/url-engine` (the
    /// `url` + `idna` crates + transitive `percent_encoding`, ~195 KB). Perry's
    /// URL parsing is otherwise hand-rolled, so a program with no URL API links
    /// none of the host-canonicalization/IDNA machinery.
    pub uses_url: bool,
    /// Whether any TS module calls `String.prototype.normalize`,
    /// `String.prototype.localeCompare`, or constructs `Intl.Collator`. Installs
    /// `perry-runtime/string-normalize` (`unicode-normalization`, ~113 KB of
    /// NFC/NFD/NFKC/NFKD tables); collation needs normalization for canonical
    /// equivalence and locale-primary weights.
    pub uses_string_normalize: bool,
    /// Whether any TS module constructs an `Intl.Segmenter`. Installs
    /// `perry-runtime/intl-segmenter` (`unicode-segmentation`, ~73 KB of UAX #29
    /// grapheme/word/sentence tables). Other `Intl.*` APIs don't need it.
    pub uses_intl_segmenter: bool,
    /// Whether any TS module names `Intl.DisplayNames`. Installs
    /// `perry-runtime/intl-display-names` (the CLDR name tables `of` reads,
    /// several MB); without it `of` returns the fallback.
    pub uses_intl_display_names: bool,
    /// The program can reach the `Intl.*` namespace surface (any `Intl`
    /// token or locale-formatting API). Gates `perry-runtime/intl-namespace`
    /// (~219 KB of constructor/option/format machinery). Over-approximates:
    /// a dynamic-code site forces it on.
    pub uses_intl_namespace: bool,
    /// Per-namespace `globalThis` member tables (`Math`/`JSON`/`Reflect`/
    /// `Atomics`). Each installs the matching `perry-runtime/global-*` member tables;
    /// set when the program mentions the name at all (call sites lower to
    /// intrinsics, so a mention means it may be used as a VALUE).
    pub uses_global_math: bool,
    pub uses_global_json: bool,
    pub uses_json_format: bool,
    pub uses_json_engine: bool,
    /// Native capabilities and computed member keys may occur in different modules.
    pub uses_computed_member_keys: bool,
    pub uses_date_computed_member_keys: bool,
    /// `Date` named in the source, as against reached through an escaped global object.
    pub uses_date_named: bool,
    pub uses_file_handle_capability: bool,
    pub uses_bun_file_capability: bool,
    pub uses_turnloop: bool,
    pub uses_bigint: bool,
    pub uses_proxy: bool,
    pub uses_global_reflect: bool,
    pub uses_global_atomics: bool,
    /// Per-group `globalThis` web-platform member tables (URL / Text* /
    /// WebSocket / webcrypto / fetch value types).
    pub uses_global_url: bool,
    pub uses_global_text: bool,
    pub uses_global_websocket: bool,
    pub uses_global_webcrypto: bool,
    pub uses_global_webfetch: bool,
    /// Some module spells a name of the `uses_global_webfetch` table (`fetch`,
    /// `Headers`, ...), and some module constructs a class of such a name. Each
    /// selects the table only with a `realm_reach` that has one of the globals.
    pub names_global_webfetch_member: bool,
    pub constructs_global_webfetch_class: bool,
    /// `process.send`/`disconnect`/`connected`/`channel` — installs `proc-ipc`.
    pub uses_proc_ipc: bool,
    /// `Intl.Locale`, `Intl.getCanonicalLocales` or `Intl.*.supportedLocalesOf`.
    /// Installs `perry-runtime/intl-locale` (ICU4X UTS #35 canonicalization and
    /// likely subtags), which `uses_intl_namespace` also installs. A program
    /// with neither runs the hand-rolled structural fallback.
    pub uses_intl_locale: bool,
    /// Whether any TS module localizes a date/time — `Intl.DateTimeFormat`, or
    /// `Date.prototype.toLocale{,Date,Time}String`. Gates
    /// `perry-runtime/intl-datetime` (`icu_datetime` + its bundled CLDR
    /// date-time patterns, for byte-parity locale formatting). When absent the
    /// runtime links the lighter hand-rolled numeric fallback instead.
    pub uses_intl_datetime: bool,
    /// Whether any TS module uses a heap-snapshot API (`v8.getHeapSnapshot` /
    /// `v8.writeHeapSnapshot`) or `process.report`. Gates
    /// `perry-runtime/diagnostics` (the cold-path JSON serializers + the
    /// `serde_json` pulled only by them, ~95 KB). The env-driven dev
    /// diagnostics (`PERRY_GC_DIAG` JSON trace, typed-feedback trace dump) ride
    /// the same feature and degrade gracefully when it's off, so they're absent
    /// from size-optimized binaries unless one of these APIs is also used.
    pub uses_diagnostics: bool,
    /// A module names an uncaught-error event or capture setter of `process`
    /// (`AppMetadata::may_take_uncaught`).
    pub may_take_uncaught: bool,
    /// Whether any TS module imports `node:dgram` (UDP sockets). Installs
    /// `perry-runtime/mod-dgram` (`crate::dgram` + `crate::dgram_reactor`,
    /// ~43 KB, incl. the `js_dgram_*` externs codegen emits direct calls to).
    /// Detected from `module: "dgram"` in the HIR (a `dgram` namespace can only
    /// arise from importing it), so a program that never imports `dgram` links
    /// none of it. NB: not via `native_module_imports`, which only tracks
    /// `requires_stdlib` modules — dgram is runtime-only.
    pub uses_dgram: bool,
    /// Whether any TS module reaches `node:child_process` or `node:cluster` (detected like
    /// `uses_dgram`: child_process is runtime-only too). A child's stdio pipes
    /// are `net.Socket`s, so such a program links perry-ext-net
    /// (`optimized_libs::well_known_iteration_set`).
    pub uses_child_process: bool,
    /// Program imports `node:test` / `node:test/reporters` — installs
    /// `perry-runtime/mod-node-test`.
    pub uses_node_test: bool,
    /// Whether any module calls `process.getBuiltinModule`. The requested
    /// module is only known at runtime, so auto-optimized runtimes must retain
    /// optional builtin namespace data such as the HTTP/2 key tables.
    pub uses_get_builtin_module: bool,
    /// The modules whose source loads `events` by a constant name, any module
    /// by a name that is no constant, or uses a loader as a value
    /// (`RealmTop::DynamicModule`). Every CommonJS
    /// wrapper is one, so a reader also looks at the lowered module.
    pub possible_events_loads: std::collections::BTreeSet<PathBuf>,
    /// A module uses the global object as a value (`globalThis[k]`, `show(
    /// globalThis)`), which reaches every global by a run-time key. Like a
    /// dynamic-code site, this is reach the source never names:
    /// `perry.dynamicCode.exclude` may leave its subsystems out, while a
    /// static use (`Temporal.Now`) is recorded in the `uses_*` flags instead.
    pub global_object_escapes: bool,
    /// Subsystems a run-time key can reach through a name the source never
    /// spells: `Date` read by a computed member (`toTemporalInstant`) and
    /// `process` read by one (`process.report`). Recorded apart from the
    /// `uses_*` flags so `perry.dynamicCode.exclude` can leave them out.
    pub reached_by_run_time_key: std::collections::BTreeSet<super::dynamic_code::DynamicGroup>,
    /// A module can obtain `node:module` without importing it by name: the
    /// global object used as a value (`globalThis[k]`), `process` read under
    /// an opaque computed key (`process[k]`, so `getBuiltinModule`), or the
    /// module loader itself used as a value (`require`, `module`). Part of
    /// the loader-hook fact (`run_pipeline::dynamic_imports`).
    pub reaches_node_module_by_value: bool,
    /// A process, loader or global object can reveal native modules through
    /// computed names. Dedicated process intrinsics do not expose that object.
    pub uses_dynamic_native_constants: bool,
    /// Whether any module reaches a loader of `node:module` (`createRequire`,
    /// `_load`, a `Module` record's `require`) or `getBuiltinModule` as a
    /// value. The entry prologue then arms the install-all hooks and the
    /// realm is full. A direct `createRequire(..)` call does not count.
    pub loads_builtins_by_value: bool,
    /// Whether any module names `upgradeToTLS`, perry's TLS upgrade of a
    /// `net.Socket`: such a program reaches TLS without importing `tls`
    /// ([`super::optimized_libs::reaches_tls`]).
    pub uses_upgrade_to_tls: bool,
    /// Whether any module imports, requires, or names (`getBuiltinModule`)
    /// `dns` / `dns/promises`. Arms the dns export router so a namespace
    /// created at runtime (a CommonJS `require('node:dns')`) reaches
    /// `lookup` / `resolve*` / `reverse`; programs without it keep those FFIs
    /// out of the link (see `js_dns_install_exports`).
    pub uses_dns: bool,
    /// Unresolved static imports the module walk found, one line each
    /// (specifier, importing `file:line`, places searched) with the importing
    /// module. The walk fails with all of them at its end
    /// (`collect_modules::unresolved`).
    pub unresolved_imports: std::collections::BTreeSet<(String, PathBuf)>,
    /// Whether `perry/thread` is imported. When true, the runtime must
    /// keep `panic = "unwind"` so that worker-thread panics translate to
    /// promise rejections via `catch_unwind` in `perry-runtime/src/thread.rs`
    /// instead of aborting the whole process.
    pub needs_thread: bool,
    /// Cross-module class field types collected post-order in
    /// `collect_modules`. Each parent module's HIR lowering pre-seeds its
    /// `LoweringContext::class_field_types` from this map so type inference
    /// can resolve `someLocal.field` where `someLocal`'s declared type is a
    /// class defined in another module. Without this, `for (const x of
    /// changeset.removes)` where `changeset: ComponentChangeset` (defined
    /// elsewhere) silently iterates 0 times because the iterable's static
    /// type is unknown and the `SetValues`/`MapEntries` wrap is skipped at
    /// `lower_decl.rs:3737-3747`. See ECS demo-simple repro / #412.
    pub cross_module_class_field_types: perry_hir::ImportedClassFields,
    /// #10848: program-wide union of built-in members the program replaces
    /// (`console.log = f`, `Object.defineProperty(Math, "max", …)`, …),
    /// scanned from each module's AST before it is lowered and installed on
    /// the lowering thread, so direct calls to a patched member lower as
    /// dynamic calls instead of binding the intrinsic.
    pub patched_builtins: perry_hir::PatchedBuiltins,
    /// Source-only realm reach; emission is unchanged in WRT3a.
    pub realm_reach: perry_hir::realm_reach::RealmReach,
    /// #10848: modules lowered so far in the current walk.
    pub patched_builtins_lowered_modules: usize,
    /// #10848: a module scanned AFTER others were already lowered added a
    /// patch they could not see, so the walk must be re-run with the final set.
    pub patched_builtins_grew_after_lower: bool,
    /// Object model step 3: the program-wide prototype-write census
    /// (`perry_hir::patched_builtins::proto_census`), scanned with the
    /// builtin patches and handed to codegen before any module is lowered.
    pub proto_census: perry_hir::ProtoCensus,
    /// Cross-module class accessor names collected alongside field types.
    /// HIR lowering uses this to avoid inferring subclass `this.x = ...`
    /// constructor writes as data fields when `x` is an inherited accessor
    /// from an imported superclass. Getter and setter names stay separate so
    /// imported accessors preserve their JavaScript descriptor capabilities.
    pub cross_module_class_accessors: perry_hir::ImportedClassAccessors,
    /// Minimum Windows version for `--target windows` builds. One of `"7"`,
    /// `"8"`, `"10"`. `"10"` (default) means "no subsystem version suffix";
    /// `"7"` and `"8"` emit `,5.1` / `,6.02` on the linker `/SUBSYSTEM:` flag
    /// so the resulting PE marks itself runnable on the older OS. See issue
    /// #303 + `docs/src/platforms/windows-7.md`. Ignored on non-Windows
    /// targets.
    pub min_windows_version: String,
    /// Resolved Windows PE subsystem override for `--target windows`. One of
    /// `"auto"` (default — use the `needs_ui` import heuristic), `"console"`,
    /// or `"windows"`. Merged from `--windows-subsystem` and perry.toml
    /// `[windows] subsystem` by `validate_windows_subsystem`. Drives the
    /// `/SUBSYSTEM:` linker flag via `windows_subsystem_needs_ui`. Ignored on
    /// non-Windows targets.
    pub windows_subsystem: String,
    /// Issue #444: canonical path of the user-supplied entry TypeScript
    /// file. `collect_modules` compares each module's canonical path
    /// against this to set `is_entry_module` on the lowering context,
    /// driving `import.meta.main`. `None` until the first `collect_modules`
    /// call canonicalizes the entry; bundle-extension entries don't update
    /// it, so their `import.meta.main` correctly resolves to false.
    pub entry_canonical: Option<PathBuf>,
    /// The CommonJS support module (`cjs_wrap::support`, imported as
    /// `perry:cjs` by every wrapped module): its path, fixed by the entry, and
    /// the wrapped modules' canonical paths in collection-finish order (its
    /// cache's keys). The walk writes it once every CommonJS module is known.
    pub cjs_support_path: Option<PathBuf>,
    pub cjs_support_keys: Vec<String>,
    /// The program's CommonJS closed-world fact (`cjs_link`), decided once
    /// every module is collected; `false` until then.
    pub cjs_closed: bool,
    /// For each module that reads imported `const`s as literals, the modules
    /// they are from, with one such binding each (`import_consts`).
    pub imported_const_owners: BTreeMap<PathBuf, BTreeMap<PathBuf, String>>,
    /// Extra perry-stdlib Cargo features the codegen-side FFI registry
    /// (`perry-codegen::ext_registry`) recorded during compilation.
    /// Populated by the drain right before `build_optimized_libs` from
    /// `OwnerKind::Stdlib { feature }` entries; unioned with the
    /// feature set `compute_required_features` derives from
    /// `native_module_imports`.
    ///
    /// Closes the #835/#846 follow-up: compiled-package code (Effect's
    /// `Stream`, …) can emit `js_readable_stream_*` FFIs without any
    /// `import "streams"` in the user TS, which leaves
    /// `native_module_imports` empty and the auto-optimize stdlib
    /// rebuild without the `bundled-streams` feature. This set lets
    /// the registry drain inject the missing feature directly.
    pub extra_stdlib_features: BTreeSet<&'static str>,
    /// #503/#5263: when true, HIR lowering refuses dynamic-dispatch on known
    /// stdlib namespaces (`process[runtimeVar]()` and similar). Default
    /// **false** (#5263 — allow): dynamic member access over a *linked*
    /// namespace can only reach methods perry already statically linked, so it
    /// is dynamic selection among a known set, not arbitrary code. The refusal
    /// is re-armed by `--lockdown` (the supply-chain gate, #496), or by an
    /// explicit opt-in: `perry.allowDynamicStdlibDispatch: false` in
    /// package.json / env `PERRY_ALLOW_DYNAMIC_STDLIB=0`. `…: true` / `=1`
    /// keeps the default-allow even under those explicit knobs (last wins). An
    /// array value (`["@scope/pkg", ...]`) is captured in
    /// `allow_dynamic_stdlib_packages` and is meaningful only while refusal is
    /// active (i.e. under lockdown / explicit re-enable).
    pub refuse_dynamic_stdlib_dispatch: bool,
    /// #5206: strict-eval mode. When true, a runtime-unknown `eval(...)` /
    /// `new Function(<dynamic body>)` site is a hard compile-time refusal
    /// (the historical behavior). When false (the default), such a site is
    /// compiled to a value that throws a descriptive `Error` only if reached,
    /// and a visible end-of-compile notice lists every degraded site. Sources,
    /// last wins: `perry.eval = "defer" | "error"` / `perry.strict = true` in
    /// package.json or perry.toml → CLI `--strict-eval`. `PERRY_ALLOW_EVAL=1`
    /// always forces this off (back-compat escape hatch).
    pub strict_eval: bool,
    /// #5230: strict mode for non-resolvable (runtime-computed) dynamic
    /// `import(...)` specifiers. When true, such a site is a hard compile error
    /// (the historical behavior). When false (the default), it is deferred to a
    /// rejected `Promise` that throws a descriptive `Error` only if reached, and
    /// recorded in the shared end-of-compile notice. Defaults to `strict_eval`
    /// so the broad `perry.strict = true` covers both; overridden by the
    /// dedicated `perry.dynamicImport = "defer" | "error"` config and the
    /// `--strict-dynamic-import` CLI flag. `PERRY_ALLOW_EVAL=1` forces it off
    /// (shared AOT escape hatch).
    pub strict_dynamic_import: bool,
    /// Files a dynamic-import/require glob enumerated from a directory. Such a
    /// file that does not parse compiles to a module that throws the
    /// `SyntaxError` when required (node fails only when a `require` actually
    /// loads it); a directly named file that does not parse stays an error.
    pub glob_candidate_files: HashSet<PathBuf>,
    /// #5245: strict mode for recognized-but-unimplemented node/stdlib APIs.
    /// When true, a reference to such an API is a hard compile-time `#463`
    /// refusal (the historical behavior). When false (the default), it is
    /// compiled to a value that throws a descriptive `Error` only if reached
    /// (so a `try/catch`-guarded probe doesn't block the build) and is recorded
    /// in the shared end-of-compile notice. Defaults to `strict_eval` so the
    /// broad `perry.strict = true` covers it; the `--strict-unimplemented` CLI
    /// flag forces it on. `PERRY_ALLOW_UNIMPLEMENTED=1` forces it off (back-compat
    /// escape hatch).
    pub strict_unimplemented: bool,
    /// #503: package names whose modules may legitimately use dynamic
    /// stdlib dispatch (`perry.allowDynamicStdlibDispatch: [...]`).
    /// Consulted per-module during HIR lowering; ignored when
    /// `refuse_dynamic_stdlib_dispatch` is false.
    pub allow_dynamic_stdlib_packages: HashSet<String>,
    /// Source files that imported a JavaScript module the resolver can
    /// only evaluate through a runtime JS engine. This Perry build is
    /// V8-free, so a non-empty list fails the build with a diagnostic naming the
    /// offending file(s). Records canonical paths; the owning package
    /// name (for `node_modules/<pkg>/...` files) is derived at
    /// diagnostic-emission time. Empty until `collect_modules` runs.
    pub js_runtime_importers: Vec<PathBuf>,
    /// Bare npm package names that were routed to a bundled well-known
    /// binding whose `compat` is `Partial` (see `well_known.rs`), even
    /// though a `node_modules/<name>` copy is present on disk. Perry
    /// auto-prefers the binding (this is the "just works" path), but the
    /// wrapper is not an audited full drop-in — so the choice is surfaced
    /// with a one-line note after collection (and, under
    /// `PERRY_REQUIRE_FAITHFUL_BINDINGS=1`, refused). Insertion-ordered
    /// dedup so the summary is stable. Empty until `collect_modules` runs.
    pub partial_binding_autoprefers: std::collections::BTreeSet<String>,
    /// #501: host-controlled per-package capability policy. Map of
    /// `<package_name>` (or `"*"` for the default) → allowed
    /// capability token list (e.g. `["fs:read", "net:fetch"]`).
    /// Parsed from `perry.permissions` in the host package.json.
    /// Empty means the pass is disabled — every dep gets the
    /// implicit "no policy = no enforcement" default for backwards
    /// compatibility.
    pub permissions: std::collections::BTreeMap<String, Vec<String>>,
    /// #501: host application's own npm package name (read from its
    /// own `package.json` `name` field). The capability walker
    /// grants this package `*` unconditionally — host code is what
    /// `--lockdown` mode (#496) is for, not per-package policy.
    pub host_package_name: Option<String>,
    /// #505: per-package exemption list for the build.rs sandbox.
    /// When `PERRY_SANDBOX_BUILDRS=1` is set, cargo invocations
    /// triggered by Perry's compile pipeline for `perry.nativeLibrary`
    /// crate builds are wrapped in `sandbox-exec` on macOS (denying
    /// network, restricting FS writes). Packages listed here run
    /// unsandboxed — escape hatch for build scripts with legitimate
    /// network needs (e.g. `bindgen` calls that fetch headers, or
    /// vendored-rebuild flows that pull crates fresh). Empty by
    /// default; populated from `perry.allowUnsandboxedBuild` in the
    /// host `package.json`.
    pub allow_unsandboxed_build: Vec<String>,
    /// #504 — when true, emit `<binary>.attest.json` next to the
    /// compiled binary. The sidecar holds SHA-256 + size +
    /// provenance metadata so downstream users can verify the
    /// binary matches its declared source via `perry verify --attest`.
    /// Sources, last wins: `perry.emitAttest` in package.json →
    /// `PERRY_EMIT_ATTEST=1` env → `--emit-attest` CLI.
    pub emit_attest: bool,
    /// #506 — when true, emit `<binary>.sandbox` next to the
    /// compiled binary on macOS containing a sandbox-exec profile
    /// derived from the build's reachable stdlib surface. Sources,
    /// last wins: `perry.emitSandbox: true` in package.json → env
    /// `PERRY_EMIT_SANDBOX=1` → CLI `--emit-sandbox`. The host
    /// invokes the binary via `sandbox-exec -f <binary>.sandbox
    /// <binary>` (documented in docs/src/cli/emit-sandbox.md).
    pub emit_sandbox: bool,
    /// #496 — `--lockdown` mode. When true, the build refuses to
    /// link `perry-jsruntime`, refuses any `perry.nativeLibrary`
    /// archive reference, and refuses any source module that
    /// reaches `child_process.*`. Sources, last wins:
    /// `perry.lockdown: true` in package.json → env
    /// `PERRY_LOCKDOWN=1` → CLI `--lockdown`. The build fails with
    /// one combined diagnostic naming every offending site so the
    /// reviewer can fix the whole surface at once.
    pub lockdown: bool,
    /// `perry.dynamicCode.exclude` in package.json: subsystems the host
    /// leaves out although a dynamic-code site (or a `globalThis` value used
    /// by a run-time key) could reach them. Empty by default: nothing is
    /// excluded. A static use (`Intl.NumberFormat`, `Temporal.Now`, ...) still
    /// keeps its subsystem.
    pub dynamic_code_exclude: std::collections::BTreeSet<super::dynamic_code::DynamicGroup>,
    /// #502: host-controlled URL/host egress allowlist
    /// (`perry.allowedHosts: [...]` in `package.json`). When
    /// non-empty, the compile-time egress pass walks every
    /// `fetch(url)` / `net.connect(host, …)` call site and refuses
    /// any literal URL/host that doesn't match a pattern in this
    /// list. Empty = pass disabled (opt-in only — see
    /// `perry-hir::egress` for the rationale).
    pub allowed_hosts: Vec<String>,
    /// #502: explicit host opt-in to non-literal egress arguments
    /// (`fetch(someVar)` and friends). Default false: a variable URL
    /// would otherwise defeat the static `grep`-the-binary egress
    /// guarantee. Source: `perry.allowDynamicHosts: true` in host
    /// `package.json`.
    pub allow_dynamic_hosts: bool,
    /// #497: host-controlled allowlist for transitive deps that ship a
    /// `perry.nativeLibrary` manifest. Default empty = nothing allowed.
    /// Read from `perry.allow.nativeLibrary` (array of strings) in the
    /// host's `package.json` only. Patterns: exact match, prefix `*`
    /// (allow-all escape hatch), or scope-style `@scope/*`.
    pub allow_native_library: Vec<String>,
    /// #497: host-controlled allowlist for package names that may be
    /// added to `perry.compilePackages`. Default empty = nothing
    /// allowed. Same pattern syntax as `allow_native_library`. Each
    /// entry the user puts in `perry.compilePackages` must also be
    /// matched by an entry here, otherwise the build refuses. This
    /// makes the dangerous "compile this random npm package into the
    /// binary" surface a two-key opt-in.
    pub allow_compile_packages: Vec<String>,
    /// #2309: tree-shaking / dead-code elimination enabled for this build.
    /// Off (default): no refusal deferral, no reachability prune, no `process.env` define-folding.
    /// Sources (any enables): `PERRY_TREE_SHAKE=1` env, or
    /// `perry.experiments.treeShake: true` in the host `package.json`.
    pub tree_shake: bool,
    /// Layer-1 dead-code elimination state across the two collection walks.
    pub export_demand: super::export_demand::ExportDemand,
    /// #2309: refusals (`new Function` RuntimeUnknown, #463 unimplemented APIs)
    /// recorded while lowering `node_modules` modules under tree-shaking,
    /// instead of hard-erroring. After reachability is computed, any whose
    /// module survived the prune is re-raised; the rest are dropped silently
    /// (the offending code never ships). Tagged with the canonical module path
    /// by the collect driver after each lower.
    pub deferred_refusals: Vec<perry_hir::DeferredRefusal>,
    /// #2309: cache of each package's `sideEffects` field, keyed by the
    /// package directory (the dir containing the owning `package.json`).
    /// Drives whether a bare side-effect import edge of a reachable module may
    /// be dropped during the prune.
    pub side_effects_cache: HashMap<PathBuf, SideEffects>,
    /// #2309 (Stage 2): build-time `process.env.X` substitutions, esbuild
    /// `define`-style. Read from `perry.define` in the host `package.json`
    /// only (same trust boundary as `compilePackages`), plus an implicit
    /// `NODE_ENV → "production"` default applied to `node_modules` code unless
    /// overridden. Keyed by the full `process.env.<NAME>` string.
    pub define: HashMap<String, DefineValue>,
    pub expression_defines: BTreeMap<String, String>,
    pub parsed_defines: perry_parser::defines::Defines,
    pub resolve_inputs: BTreeSet<PathBuf>,
    /// The program's class numbering.
    pub(crate) class_ids: perry_hir::ClassIds,
    /// What each module read and left behind, when the program is recorded.
    pub(crate) walk_records: Option<Box<super::collect_modules::record::WalkRecords>>,
    /// Where the build notes the LLVM units of each module, when they are
    /// compared with another build's.
    pub(crate) unit_names: Option<super::dev_session::UnitNames>,
    /// What the passes over the finished program found in the session's last
    /// build, module by module.
    pub(crate) pass_results: Option<std::sync::Arc<super::pass_results::KeptPasses>>,
    /// Which program the walks of a session came to.
    pub(crate) walked: Option<super::collect_modules::record::Walked>,
    /// The identities of the final modules, once the HIR is final and where
    /// this build keeps results.
    pub(crate) final_identities: super::pass_results::Identities,
    /// #5247 (CJS-wrap coordinate skew): for each CommonJS module rewritten by
    /// `cjs_wrap::wrap_commonjs_for_target`, the final wrapped source
    /// text plus the number of newline characters the injected wrapper prefix
    /// prepended before the original module body. Under `--debug-symbols` or a
    /// text opt report, codegen resolves a node's wrapped-coordinate
    /// `byte_offset` to a line by deducting this prefix line count and looking
    /// up the wrapped source — so a throw renders `at <module>:<original-line>`
    /// rather than a line shifted by the preamble. Empty unless
    /// source locations are requested, keeping the default build allocation-free.
    pub cjs_wrap_debug_sources: HashMap<PathBuf, CjsWrapDebugSource>,
    /// Emit CJS dependency diagnostics on discovery, avoiding repeat analysis
    /// during the cross-module bootstrap recollection pass (#10438).
    pub cjs_require_diagnostics: bool,
    /// #5247 / #7036: whether a later compiler stage needs source locations.
    /// Gates CJS-wrap source mapping capture for debug symbols and text opt
    /// reports, so the default build never records `cjs_wrap_debug_sources`.
    pub debug_symbols: bool,
    /// `--native-debug`.
    pub native_debug: bool,
    /// `--native-sanitize`.
    pub native_sanitize: Option<perry_codegen::native_mode::Sanitizer>,
    /// Off under `--emit-types`: an inlined call no longer reaches its
    /// callee, so the facts the annotations come from would miss its
    /// arguments. The inliner's other passes still run.
    pub inline_functions: bool,
    /// `err.stack` can name a function the HIR inliner copied.
    pub copied_frames_named: bool,
    /// What the copies of loop helpers added to the modules so far
    /// (`perry_transform::inline::set_program_growth`).
    pub loop_copy_growth: perry_transform::inline::ProgramGrowth,
    /// The exports each finished module assigns again (`assigned_imports`).
    pub assigned_exports: HashMap<PathBuf, Option<HashSet<String>>>,
    /// Worker threads that prepare module sources ahead of the module walk.
    /// `None` sizes them from the available parallelism; `Some(0)` prepares
    /// every module on the walk thread. Output is the same either way.
    pub source_prep_workers: Option<usize>,
}

/// #5247 / #7036: source mapping for a CJS-wrapped module, used by debug
/// locations and text opt reports. See `cjs_wrap_debug_sources`.
#[derive(Debug, Clone, PartialEq)]
pub struct CjsWrapDebugSource {
    /// The WRAPPED module source text (the injected-IIFE text perry parsed).
    /// Byte offsets on the HIR are in these coordinates, so codegen counts
    /// newlines against this to get the wrapped line number.
    pub wrapped_source: String,
    /// Newlines in the injected wrapper prefix that precede the original body
    /// in the wrapped text. A wrapped 1-based line `L` maps to original line
    /// `L - prefix_line_count` (clamped; offsets inside the preamble itself —
    /// `L <= prefix_line_count` — map to no location).
    pub prefix_line_count: u32,
}

/// #2309: a package's declared `sideEffects` (package.json). `Unknown` (the
/// default for an absent/unparseable field) is treated as side-effectful —
/// the conservative choice that never drops code.
#[derive(Debug, Clone)]
pub enum SideEffects {
    /// `"sideEffects": false` — no module in the package has observable
    /// top-level side effects; bare side-effect import edges are droppable.
    None,
    /// `"sideEffects": true`, absent, or unparseable — treat every module as
    /// side-effectful (conservative).
    Unknown,
    /// `"sideEffects": ["glob", ...]` — only files matching a glob have side
    /// effects; others are droppable. Globs are relative to the package dir.
    #[allow(dead_code)]
    // #2309 PR1: glob list captured for future per-file matching, not yet read
    Globs(Vec<String>),
}

/// #2309 (Stage 2): a build-time `define` value. Parsed from `perry.define`
/// (JSON value) into a folded HIR literal.
#[derive(Debug, Clone, PartialEq)]
pub enum DefineValue {
    Str(String),
    Bool(bool),
    Number(f64),
    Null,
}

impl std::fmt::Debug for CompilationContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CompilationContext")
            .field("native_modules", &self.native_modules.len())
            .field("js_modules", &self.js_modules.len())
            .field("type_checker", &self.type_checker.is_some())
            .finish()
    }
}

#[cfg(test)]
impl CompilationContext {
    /// `Temporal` is linked by a static use or a run-time key (test helper).
    pub(crate) fn temporal_reached(&self) -> bool {
        self.uses_temporal
            || self
                .reached_by_run_time_key
                .contains(&super::dynamic_code::DynamicGroup::Temporal)
    }
    /// The diagnostics subsystem likewise.
    pub(crate) fn diagnostics_reached(&self) -> bool {
        self.uses_diagnostics
            || self
                .reached_by_run_time_key
                .contains(&super::dynamic_code::DynamicGroup::Diagnostics)
    }
}

impl CompilationContext {
    /// Does a linked native addon reach `reach`? An addon reaches what its
    /// Node-API imports reach; an open one (`World`) reaches everything.
    pub fn native_addons_reach(&self, reach: perry_runtime_manifest::NodeApiReach) -> bool {
        use perry_runtime_manifest::NodeApiReach;
        self.native_addons
            .values()
            .any(|addon| addon.reach.contains(&NodeApiReach::World) || addon.reach.contains(&reach))
    }

    /// The Node-API symbols the host links and exports: what its addons
    /// import. An open addon can look any export up at run time (`dlsym`, a
    /// library of its own), so with one the host exports its whole inventory.
    pub fn node_api_host_exports(&self) -> Vec<&'static str> {
        let open = self.native_addons_reach(perry_runtime_manifest::NodeApiReach::World);
        perry_runtime_manifest::node_api_host_symbols()
            .filter(|symbol| {
                !self.native_addons.is_empty()
                    && (open
                        || self
                            .native_addons
                            .values()
                            .any(|addon| addon.node_api_imports.contains(*symbol)))
            })
            .collect()
    }

    /// Perry C functions available to approved native addons.
    ///
    /// Export the full, currently small inventory whenever an addon is linked.
    /// A shared library used by the addon can call these functions without
    /// leaving an import in the top-level addon binary for our scanner to see.
    /// Projects without native addons keep the exports out of the host binary.
    pub fn perry_c_host_exports(&self) -> Vec<&'static str> {
        perry_runtime_manifest::perry_c_host_symbols()
            .filter(|_| !self.native_addons.is_empty())
            .collect()
    }

    /// The C entry points a host calls `@tool` methods through, exported
    /// only when the program declares one.
    pub fn tool_host_exports(&self) -> Vec<&'static str> {
        if self.declares_tools {
            vec!["perry_intent_dispatch", "perry_intent_free"]
        } else {
            Vec::new()
        }
    }

    pub fn new(project_root: PathBuf) -> Self {
        Self {
            native_modules: Default::default(),
            native_files: Default::default(),
            has_build_time_execution: false,
            analysis_out_of_memory: false,
            macro_import_stack: Vec::new(),
            reexport_pruner: Default::default(),
            inline_pool: Default::default(),
            uses_worker_threads: false,
            uses_thread_codec: false,
            uses_date: false,
            uses_perf_hooks: false,
            uses_performance_now: false,
            uses_os: false,
            reaches_process_stdio: false,
            uses_messaging: false,
            uses_event_target: false,
            uses_navigator: false,
            declares_tools: false,
            app_intents_swift: None,
            uses_typedarray: false,
            has_opaque_imports: false,
            uses_promises: false,
            uses_iterators: false,
            uses_string_methods: false,
            uses_collections: false,
            uses_object_statics: false,
            worker_url_candidates: Vec::new(),
            worker_url_accepted: Vec::new(),
            worker_url_entries: Vec::new(),
            js_modules: BTreeMap::new(),
            declaration_sidecars: BTreeMap::new(),
            import_map: BTreeMap::new(),
            needs_wasm_runtime: false,
            bun_platform: false,
            native_browser_code_type: None,
            needs_ui: false,
            web_dom_is_closed: false,
            web_ffi: false,
            harmonyos_index_ets: None,
            needs_plugins: false,
            needs_stdlib: false,
            cache_root: project_root.clone(),
            cache_dir: super::object_cache::resolve_cache_dir(&project_root, None),
            project_root,
            native_libraries: Vec::new(),
            native_addon_packages: BTreeSet::new(),
            native_addon_wasm: BTreeMap::new(),
            native_addons: BTreeMap::new(),
            native_addon_paths: BTreeMap::new(),
            package_aliases: HashMap::new(),
            solid_jsx: Default::default(),
            solid_client: false,
            solid_client_recollect: false,
            compile_packages: HashSet::new(),
            package_wildcard: None,
            auto_skipped_node_addon_packages: HashSet::new(),
            aot_discovered_modules: HashSet::new(),
            embedded_assets: Vec::new(),
            bunfs_root: None,
            file_loader_asset_paths: HashSet::new(),
            text_loader_asset_paths: HashSet::new(),
            file_loader_asset_names: HashMap::new(),
            generated_asset_modules: BTreeMap::new(),
            module_aliases: BTreeMap::new(),
            module_file_aliases: BTreeMap::new(),
            module_prefix_overrides: HashMap::new(),
            precompile_capture: false,
            precompile_results: HashMap::new(),
            fast_math: false,
            fp_contract_mode: perry_codegen::FpContractMode::Off,
            app_metadata: perry_codegen::AppMetadata::default(),
            compile_package_dirs: BTreeSet::new(),
            checked_compile_package_native_addon_roots: HashSet::new(),
            native_addon_wrapper_roots: BTreeSet::new(),
            cjs_demanded_exports: BTreeMap::new(),
            cjs_wrap_closed: false,
            codegen_steps: Vec::new(),
            codegen_dir: None,
            type_checker: None,
            resolve_cache: HashMap::new(),
            node_modules_cache: HashMap::new(),
            needs_geisterhand: false,
            geisterhand_port: 7676,
            native_module_imports: BTreeSet::new(),
            native_routing: super::optimized_libs::native_routing(),
            uses_data_url_dynamic_import: false,
            uses_dynamic_import_options: false,
            uses_fetch: false,
            uses_crypto_builtins: false,
            reads_global_object_crypto: false,
            names_crypto_library_member: false,
            crypto_names_open: false,
            uses_zlib_brotli: false,
            uses_zlib_zstd: false,
            uses_web_compression_stream: false,
            uses_regex: false,
            uses_regex_unicode: false,
            uses_temporal: false,
            uses_event_emitter: false,
            uses_url: false,
            uses_string_normalize: false,
            uses_intl_segmenter: false,
            uses_intl_display_names: false,
            uses_intl_namespace: false,
            uses_global_math: false,
            uses_global_json: false,
            uses_json_format: false,
            uses_json_engine: false,
            uses_computed_member_keys: false,
            uses_date_computed_member_keys: false,
            uses_date_named: false,
            uses_file_handle_capability: false,
            uses_bun_file_capability: false,
            uses_turnloop: false,
            uses_bigint: false,
            uses_proxy: false,
            uses_global_reflect: false,
            uses_global_atomics: false,
            uses_global_url: false,
            uses_global_text: false,
            uses_global_websocket: false,
            uses_global_webcrypto: false,
            uses_global_webfetch: false,
            names_global_webfetch_member: false,
            constructs_global_webfetch_class: false,
            uses_proc_ipc: false,
            uses_intl_locale: false,
            uses_intl_datetime: false,
            uses_diagnostics: false,
            may_take_uncaught: false,
            uses_dgram: false,
            uses_child_process: false,
            uses_node_test: false,
            uses_get_builtin_module: false,
            possible_events_loads: Default::default(),
            global_object_escapes: false,
            reached_by_run_time_key: Default::default(),
            reaches_node_module_by_value: false,
            uses_dynamic_native_constants: false,
            loads_builtins_by_value: false,
            uses_upgrade_to_tls: false,
            uses_dns: false,
            unresolved_imports: Default::default(),
            needs_thread: false,
            cross_module_class_field_types: Default::default(),
            patched_builtins: Default::default(),
            realm_reach: Default::default(),
            patched_builtins_lowered_modules: 0,
            patched_builtins_grew_after_lower: false,
            proto_census: Default::default(),
            cross_module_class_accessors: Default::default(),
            min_windows_version: "10".to_string(),
            windows_subsystem: "auto".to_string(),
            entry_canonical: None,
            cjs_support_path: None,
            cjs_support_keys: Vec::new(),
            cjs_closed: false,
            imported_const_owners: BTreeMap::new(),
            extra_stdlib_features: BTreeSet::new(),
            // #5263: default-allow dynamic stdlib member access. Dynamic
            // `fs[name]` over the *linked* namespace can only select among
            // methods perry already statically linked (dynamic selection of a
            // known set, not arbitrary code), so it is safe by default and is
            // needed by legitimate packages (graceful-fs's symbol-keyed retry
            // queue, fs-extra's `fs[method]` wrapping). The refusal is re-armed
            // under `--lockdown` (the supply-chain gate) or by an explicit
            // `perry.allowDynamicStdlibDispatch: false` / `PERRY_ALLOW_DYNAMIC_STDLIB=0`.
            refuse_dynamic_stdlib_dispatch: false,
            strict_eval: false,
            strict_dynamic_import: false,
            glob_candidate_files: HashSet::new(),
            strict_unimplemented: false,
            allow_dynamic_stdlib_packages: HashSet::new(),
            js_runtime_importers: Vec::new(),
            partial_binding_autoprefers: std::collections::BTreeSet::new(),
            permissions: std::collections::BTreeMap::new(),
            host_package_name: None,
            allow_unsandboxed_build: Vec::new(),
            emit_attest: false,
            emit_sandbox: false,
            lockdown: false,
            dynamic_code_exclude: Default::default(),
            allowed_hosts: Vec::new(),
            allow_dynamic_hosts: false,
            allow_native_library: Vec::new(),
            allow_compile_packages: Vec::new(),
            tree_shake: false,
            export_demand: Default::default(),
            deferred_refusals: Vec::new(),
            side_effects_cache: HashMap::new(),
            define: HashMap::new(),
            expression_defines: BTreeMap::new(),
            parsed_defines: perry_parser::defines::Defines::default(),
            resolve_inputs: BTreeSet::new(),
            class_ids: perry_hir::ClassIds::sequential(1),
            walk_records: None,
            unit_names: None,
            pass_results: None,
            walked: None,
            final_identities: Default::default(),
            cjs_wrap_debug_sources: HashMap::new(),
            cjs_require_diagnostics: true,
            debug_symbols: false,
            native_debug: false,
            native_sanitize: None,
            inline_functions: true,
            copied_frames_named: true,
            loop_copy_growth: Default::default(),
            assigned_exports: HashMap::new(),
            source_prep_workers: None,
        }
    }
}

/// A prebuilt Node-API binary selected by the ordinary module resolver.
/// `source_path` and `package_dir` are compile-time inputs only; generated
/// code and sidecar manifests use `logical_id` and `entry_relative` so build
/// machine paths never enter an artifact or cache key.
#[derive(Debug, Clone, PartialEq)]
pub struct NativeAddonModule {
    pub logical_id: String,
    pub package: String,
    pub version: String,
    pub source_path: PathBuf,
    pub package_dir: PathBuf,
    pub entry_relative: PathBuf,
    /// Package entries ship their runtime package-local payload so adjacent
    /// data/shared libraries remain available. Exact project-path entries ship
    /// only the explicitly authorized `.node` file.
    pub ship_package_payload: bool,
    /// What the addon reaches beyond the values the program hands it: the
    /// marks of its Node-API imports (`node_api_host_symbols.txt`).
    /// `NodeApiReach::World` makes it open, a dynamic-code site.
    pub reach: BTreeSet<perry_runtime_manifest::NodeApiReach>,
    /// The Node-API symbols the addon imports (`napi_*`, `node_api_*`).
    pub node_api_imports: BTreeSet<String>,
    /// WASI: the addon's wasm32 archives, linked into the program; empty for
    /// a loaded (sidecar) addon.
    #[cfg(feature = "target-wasi")]
    pub wasm_archives: Vec<PathBuf>,
}

/// External native library manifest parsed from package.json `perry.nativeLibrary` field
#[derive(Debug, Clone, PartialEq)]
pub struct NativeLibraryManifest {
    /// Package module name (e.g., "@honeide/editor")
    pub module: String,
    /// `perry.nativeLibrary.abiVersion` — semver range of the manifest ABI
    /// the wrapper declares it was built against. Validated against the
    /// ABIs this build implements, `perry_api_manifest::NativeAbiVersion`
    /// (#466 Phase 2). `None` warns and reads as the oldest supported ABI.
    /// See `docs/src/native-libraries/manifest-v1.md`.
    pub abi_version: Option<String>,
    /// `perry.nativeLibrary.programAccess: "handed"`: the library reaches
    /// program values only through what its calls are handed (jsvalue
    /// arguments, and the arguments of closures it was handed). The facts
    /// read it (`NativeSignature::handed`); the link stage verifies it.
    pub handed_only: bool,
    /// FFI function declarations
    pub functions: Vec<NativeFunctionDecl>,
    /// Target-specific build configuration
    pub target_config: Option<TargetNativeConfig>,
}

/// An FFI function declaration from a native library manifest
#[derive(Debug, Clone, PartialEq)]
pub struct NativeFunctionDecl {
    pub name: String,
    pub params: Vec<perry_api_manifest::NativeAbiType>,
    pub returns: perry_api_manifest::NativeAbiType,
}

/// Backend package metadata a native library can attach to a target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum NativeBackend {
    Metal,
    Vulkan,
    D3d12,
}

impl NativeBackend {
    pub fn as_str(self) -> &'static str {
        match self {
            NativeBackend::Metal => "metal",
            NativeBackend::Vulkan => "vulkan",
            NativeBackend::D3d12 => "d3d12",
        }
    }
}

/// Optional package metadata for backend-owned artifacts. This is
/// intentionally descriptive: Perry packages and copies artifacts but
/// does not create an app-level graphics API surface from this block.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NativeBackendPackageMetadata {
    pub name: Option<String>,
    pub version: Option<String>,
    pub kind: Option<String>,
}

/// Backend-specific packaging metadata nested under
/// `perry.nativeLibrary.targets.<target>.backends.<backend>`.
#[derive(Debug, Clone, PartialEq)]
pub struct NativeBackendConfig {
    pub backend: NativeBackend,
    /// False means the backend is intentionally unavailable for this
    /// target and should not add link/resource metadata.
    pub available: bool,
    pub unavailable_reason: Option<String>,
    /// Optional backend-specific archive to link in addition to the
    /// target-level `prebuilt` / `crate` output.
    pub prebuilt: Option<PathBuf>,
    pub frameworks: Vec<String>,
    pub libs: Vec<String>,
    pub lib_dirs: Vec<PathBuf>,
    pub pkg_config: Vec<String>,
    /// Source shaders that may require backend tools (`xcrun metal`,
    /// `glslc`, `dxc`) to build during packaging.
    pub shader_sources: Vec<PathBuf>,
    /// Precompiled shader/resource outputs (`.metallib`, `.spv`,
    /// `.cso`/`.dxil`, etc.) that Perry should package directly.
    pub shader_outputs: Vec<PathBuf>,
    /// Backend-owned resource files or directories copied into bundle
    /// resource output when the target has one.
    pub resources: Vec<PathBuf>,
    pub package: NativeBackendPackageMetadata,
}

/// Target-specific native library build configuration
#[derive(Debug, Clone, PartialEq)]
pub struct TargetNativeConfig {
    /// False means the package explicitly does not ship this target.
    /// Compile/link should skip it without treating missing crate/lib
    /// metadata as an error.
    pub available: bool,
    pub unavailable_reason: Option<String>,
    pub crate_path: PathBuf,
    pub lib_name: String,
    /// If set, the absolute path to a prebuilt static library that the
    /// linker should consume directly. Skips the cargo build step
    /// entirely — `crate_path` is not used when this is `Some`.
    ///
    /// Resolved from the manifest's `prebuilt:` string (issue #860): a
    /// node-style module path like
    /// `@bloomengine/engine-darwin-arm64/lib/libbloom_macos.a` that
    /// points into a sibling package installed via npm
    /// `optionalDependencies` (the esbuild / sharp / swc / lightningcss
    /// distribution pattern).
    pub prebuilt: Option<PathBuf>,
    pub frameworks: Vec<String>,
    /// Vendored Apple frameworks linked *only* when an opt-in env var
    /// resolves to a directory holding them (issue #1304). Unlike
    /// `frameworks` (system frameworks, always linked from the SDK's
    /// `System/Library/Frameworks`), these come from a third-party SDK
    /// the app dev builds/downloads locally — e.g. GoogleSignIn for
    /// `@perryts/google-auth`. Each entry is passed as `-framework
    /// <name>`, gated on `frameworks_env`.
    ///
    /// Contract is **static frameworks only**: `-framework` links the
    /// archive directly with no `.app/Frameworks/` embed or rpath, so
    /// the vendored `.framework` must contain a static Mach-O. Dynamic
    /// frameworks (CocoaPods-built GoogleSignIn) would also need
    /// embedding + an `@executable_path/Frameworks` rpath, which is not
    /// yet implemented (see #1304's open question).
    pub optional_frameworks: Vec<String>,
    /// Name of the environment variable that points at the directory
    /// holding the `optional_frameworks` (issue #1304). When set and the
    /// referenced path is an existing directory, the link line gains
    /// `-F <dir>` plus one `-framework` per `optional_frameworks` entry.
    /// When unset (or the path is missing), the optional frameworks are
    /// skipped silently — the wrapper's Swift bridge `#if
    /// canImport(...)` fallback already compiles a no-SDK code path, so
    /// the build still links and returns a runtime "framework not
    /// linked" result instead of failing.
    pub frameworks_env: Option<String>,
    pub libs: Vec<String>,
    /// Extra `-L`/`/LIBPATH:` search paths to hand the linker before the
    /// `libs` entries are resolved. Anchored to the manifest's
    /// `package_dir`, so relative entries in `package.json` resolve
    /// against the package, not the user's cwd.
    pub lib_dirs: Vec<PathBuf>,
    pub pkg_config: Vec<String>,
    /// Target-level resource files or directories copied into bundle
    /// resource output when the target has one.
    pub resources: Vec<PathBuf>,
    /// Target-level precompiled shader/resource outputs copied into
    /// bundle resource output when the target has one.
    pub shader_outputs: Vec<PathBuf>,
    /// Backend-specific packaging metadata for Metal, Vulkan, and D3D12.
    pub backends: Vec<NativeBackendConfig>,
    /// Swift sources (absolute paths) to compile via swiftc and link into the
    /// final binary. Used by `--features watchos-swift-app` so a native lib
    /// can ship its own `@main struct App: App` SwiftUI root.
    pub swift_sources: Vec<PathBuf>,
    /// Metal shader sources (absolute paths) to compile via `xcrun metal` and
    /// pack into `<app>.app/default.metallib`. Consumed at runtime by SwiftUI's
    /// `ShaderLibrary.default` / Metal's dynamic loader — not linked. iOS /
    /// tvOS / watchOS only.
    pub metal_sources: Vec<PathBuf>,
    /// `hostSurface`: the provider's host-surface-v1 manifest for this
    /// target (HOSTSURF §6), the declaration of the globals and DOM objects
    /// its host code gives the program. Whole-program facts read it.
    pub host_surface: Option<PathBuf>,
}
