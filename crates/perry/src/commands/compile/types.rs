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
    #[default]
    Json,
    Markdown,
    Mcp,
    Swift,
}

/// JavaScript host compatibility surface exposed to compiled code.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, clap::ValueEnum)]
pub enum JavaScriptPlatform {
    #[default]
    Node,
    Bun,
}

/// How the whole-program analysis (the facts) is used (`--facts`, owner
/// 2026-12-17). See docs/src/cli/performance.md.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum FactsMode {
    // Past the `--facts-budget` the build finishes without whole-program optimization.
    Production,
    // No whole-program analysis.
    Off,
    // No budget: the analysis stops at the first value it cannot know, or lists
    // every one with `--facts-list-unknown`.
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

/// The groups `perry compile --help` prints, in the order of the fields below.
/// A field without one is a common flag, which `-h` shows too.
const TARGET: &str = "Target";
const SOURCE: &str = "Source and modules";
const OUTPUT: &str = "Output";
const SPEED: &str = "Speed and size";
const CHECKS: &str = "Checks and security";
const EMBEDDING: &str = "Embedding files";
const TESTING: &str = "UI testing";
const COMPILER: &str = "Debugging the compiler";

#[derive(Args, Debug)]
#[command(after_help = "\
Examples:
  perry compile main.ts -o app
  perry compile main.ts -o app --target linux

Documentation: https://docs.perryts.com/cli/flags.html")]
pub struct CompileArgs {
    /// The TypeScript file the program starts with
    pub input: PathBuf,

    /// Where to write the program; a directory for --target web
    #[arg(short, long, value_name = "PATH")]
    pub output: Option<PathBuf>,

    /// Platform to build for, such as ios, android or web (default: this computer)
    #[arg(long)]
    pub target: Option<String>,

    /// Build faster, for a slower program
    #[arg(long)]
    pub debug: bool,

    /// Keep function names and line numbers for debuggers and crash reports
    #[arg(long)]
    pub debug_symbols: bool,

    /// Check types with the project's own TypeScript before compiling
    #[arg(long)]
    pub type_check: bool,

    /// Put a file, directory or glob pattern inside the program (repeatable)
    #[arg(long, value_name = "PATTERN")]
    pub embed: Vec<String>,

    /// Compile everything again instead of reusing earlier results
    #[arg(long)]
    pub no_cache: bool,

    /// Runtime whose global APIs the program sees
    #[arg(long, value_enum, default_value_t, help_heading = TARGET)]
    pub platform: JavaScriptPlatform,

    /// C library for Linux: glibc (default) or musl, which makes a fully static program
    #[arg(long, help_heading = TARGET)]
    pub libc: Option<String>,

    /// Oldest processor the program must run on, such as x86-64-v2, or native for this computer's
    #[arg(long, value_name = "CPU", help_heading = TARGET)]
    pub march: Option<String>,

    /// WASI version for --target wasi: 2 (default) or 1
    #[arg(
        long,
        value_name = "VERSION",
        value_parser = ["1", "2"],
        hide_possible_values = true,
        help_heading = TARGET
    )]
    pub wasi_preview: Option<String>,

    /// Also write a Brotli copy of each file of a --target web page
    #[arg(long, help_heading = TARGET)]
    pub brotli: bool,

    /// Shorten names and whitespace in the output of --target web-legacy
    #[arg(long, help_heading = TARGET)]
    pub minify: bool,

    /// Bundle identifier of the app, required for widget targets
    #[arg(long, value_name = "ID", help_heading = TARGET)]
    pub app_bundle_id: Option<String>,

    /// Write the Swift source of an Apple widget without building it
    #[arg(long, help_heading = TARGET)]
    pub skip_swift_build: bool,

    /// Oldest Windows version the program must run on: 7, 8 or 10
    #[arg(
        long,
        value_name = "VERSION",
        default_value = "10",
        help_heading = TARGET
    )]
    pub min_windows_version: String,

    /// Whether a Windows program opens a console: auto, console or windows
    #[arg(
        long,
        value_name = "KIND",
        default_value = "auto",
        help_heading = TARGET
    )]
    pub windows_subsystem: String,

    /// Keystore that signs a HarmonyOS app (.p12)
    #[arg(long, value_name = "FILE", help_heading = TARGET)]
    pub p12_keystore: Option<PathBuf>,

    /// Password of the HarmonyOS keystore
    #[arg(long, value_name = "PASSWORD", help_heading = TARGET)]
    pub p12_password: Option<String>,

    /// Certificate chain of a HarmonyOS app (.cer or .pem)
    #[arg(long, value_name = "FILE", help_heading = TARGET)]
    pub harmonyos_cert: Option<PathBuf>,

    /// Provisioning profile of a HarmonyOS app (.p7b)
    #[arg(long, value_name = "FILE", help_heading = TARGET)]
    pub harmonyos_profile: Option<PathBuf>,

    /// Name of the key in the HarmonyOS keystore (default: debugKey)
    #[arg(long, value_name = "NAME", help_heading = TARGET)]
    pub harmonyos_key_alias: Option<String>,

    /// Replace a global name in the source with an expression (repeatable)
    #[arg(long, value_name = "NAME=EXPR", help_heading = SOURCE)]
    pub define: Vec<String>,

    /// Set __feature_NAME__ to 1 for each name in a comma-separated list
    #[arg(long, value_name = "NAMES", help_heading = SOURCE)]
    pub features: Option<String>,

    /// Use a file of your choice for a module (repeatable)
    #[arg(long, value_name = "SPECIFIER=FILE", help_heading = SOURCE)]
    pub module_alias: Vec<String>,

    /// Make source paths in the program relative to this directory
    #[arg(long, value_name = "DIR", help_heading = SOURCE)]
    pub source_root: Option<PathBuf>,

    /// Path the program shows for --source-root, or @entry for its own directory (default: /)
    #[arg(long, value_name = "PATH", help_heading = SOURCE)]
    pub source_root_target: Option<String>,

    /// Skip the perry.codegen commands of package.json
    #[arg(long, help_heading = SOURCE)]
    pub no_codegen: bool,

    /// Compile the extensions found in this directory into the program
    #[arg(long, value_name = "DIR", help_heading = SOURCE)]
    pub bundle_extensions: Option<PathBuf>,

    /// Include WebAssembly support even if the source never names WebAssembly
    #[arg(long, help_heading = SOURCE)]
    pub enable_wasm_runtime: bool,

    /// What to build
    #[arg(
        long,
        value_name = "TYPE",
        default_value = "executable",
        value_parser = ["executable", "dylib", "staticlib", "cdylib", "cstaticlib"],
        help_heading = OUTPUT
    )]
    pub output_type: String,

    /// Write object files and do not link them
    #[arg(long, help_heading = OUTPUT)]
    pub no_link: bool,

    /// Keep the object files after linking
    #[arg(long, help_heading = OUTPUT)]
    pub keep_intermediates: bool,

    /// Directory for the build cache (default: node_modules/.cache/perry)
    #[arg(long, value_name = "DIR", help_heading = OUTPUT)]
    pub cache_dir: Option<PathBuf>,

    /// Write a list of the program's @tool methods to this file
    #[arg(long, value_name = "PATH", help_heading = OUTPUT)]
    pub emit_intents: Option<PathBuf>,

    /// Format of the --emit-intents file
    #[arg(
        long,
        value_enum,
        default_value_t,
        value_name = "FORMAT",
        help_heading = OUTPUT
    )]
    pub intents_format: IntentsFormat,

    /// Let the host program unload a staticlib while it runs
    #[arg(long, help_heading = OUTPUT)]
    pub unloadable_image: bool,

    #[command(flatten)]
    pub speed: SpeedArgs,

    #[command(flatten)]
    pub checks: CheckArgs,

    /// Make the embedded files available through node:sea
    #[arg(long, help_heading = EMBEDDING)]
    pub sea: bool,

    /// Create a module that lists the files of a directory (repeatable)
    #[arg(long, value_name = "SPECIFIER=DIR", help_heading = EMBEDDING)]
    pub asset_module: Vec<String>,

    /// Directory that holds the files a Bun program reads from /$bunfs/root/
    #[arg(long, value_name = "DIR", help_heading = EMBEDDING)]
    pub bunfs_root: Option<PathBuf>,

    /// Include a server that lets tests control the user interface
    #[arg(long, help_heading = TESTING)]
    pub enable_geisterhand: bool,

    /// Port of the test server, which this flag also turns on (default: 7676)
    #[arg(long, value_name = "PORT", help_heading = TESTING)]
    pub geisterhand_port: Option<u16>,

    #[command(flatten)]
    pub compiler: CompilerDebugArgs,

    #[command(flatten)]
    pub native_host: NativeHostArgs,

    /// Turn off the small runtime of programs that only print constants
    #[arg(long, hide = true)]
    pub no_auto_optimize: bool,

    /// The same as --no-auto-optimize
    #[arg(long, hide = true)]
    pub minimal_stdlib: bool,

    /// Files whose macros are being expanded, set by the compiler itself
    #[arg(long, hide = true)]
    pub macro_import_stack: Vec<PathBuf>,

    /// The global `--quiet`: silences the compile warnings that honour it.
    #[arg(skip)]
    pub quiet: bool,
}

// No doc comments on these groups: clap would print them as the help of the command.
#[derive(Args, Debug, Default)]
pub struct SpeedArgs {
    /// Allow faster arithmetic whose last digits can differ from Node
    #[arg(long, help_heading = SPEED)]
    pub fast_math: bool,

    /// Join a multiply and an add into one step (default: off, or fast with --fast-math)
    #[arg(
        long,
        value_name = "MODE",
        value_parser = ["off", "on", "fast"],
        help_heading = SPEED
    )]
    pub fp_contract: Option<String>,

    /// How much source text Function.toString() keeps (default: full)
    #[arg(
        long,
        value_name = "AMOUNT",
        value_parser = ["full", "header"],
        help_heading = SPEED
    )]
    pub function_source: Option<String>,

    /// Build a program that records which functions run first
    #[arg(long, conflicts_with = "function_order", help_heading = SPEED)]
    pub record_function_order: bool,

    /// Place the functions of a recording together, for a faster start
    #[arg(long, value_name = "FILE", help_heading = SPEED)]
    pub function_order: Option<PathBuf>,

    /// Write a report of what takes space in the program
    #[arg(long, help_heading = SPEED)]
    pub report_size: bool,

    /// Whether to analyze the whole program to make it faster (default: production)
    #[arg(long, value_enum, value_name = "MODE", help_heading = SPEED)]
    pub facts: Option<FactsMode>,

    /// Work limit of the whole-program analysis, in units (default: unlimited)
    #[arg(long, value_name = "UNITS", help_heading = SPEED)]
    pub facts_budget: Option<String>,

    /// Memory limit of the whole-program analysis, in GB or unlimited (default: half the memory)
    #[arg(long, value_name = "GB", help_heading = SPEED)]
    pub facts_memory: Option<String>,
}

#[derive(Args, Debug, Default)]
pub struct CheckArgs {
    /// Refuse a program that can start other programs or load native libraries
    #[arg(long, help_heading = CHECKS)]
    pub lockdown: bool,

    /// Fail if a dynamic import() names a module only at run time
    #[arg(long, help_heading = CHECKS)]
    pub strict_dynamic_import: bool,

    /// Fail if the source uses a Node API that Perry does not have
    #[arg(long, help_heading = CHECKS)]
    pub strict_unimplemented: bool,

    /// Let obj[key] = value change the prototype when key is "__proto__"
    #[arg(long, help_heading = CHECKS)]
    pub allow_computed_proto_writes: bool,

    /// Let obj[key] = value replace a built-in function
    #[arg(long, help_heading = CHECKS)]
    pub allow_computed_builtin_writes: bool,

    /// Check the memory of "use native" files while the program runs (macOS and Linux)
    #[arg(long, help_heading = CHECKS)]
    pub native_debug: bool,

    /// Build "use native" files with an LLVM sanitizer (macOS and Linux)
    #[arg(
        long,
        value_name = "KIND",
        value_parser = ["thread", "address"],
        help_heading = CHECKS
    )]
    pub native_sanitize: Option<String>,

    /// Write a file with the program's hash, for perry verify --attest
    #[arg(long, help_heading = CHECKS)]
    pub emit_attest: bool,

    /// Write a macOS sandbox profile for the program
    #[arg(long, help_heading = CHECKS)]
    pub emit_sandbox: bool,
}

#[derive(Args, Debug, Default)]
pub struct CompilerDebugArgs {
    /// Print the compiler's internal form of the program
    #[arg(long, help_heading = COMPILER)]
    pub print_hir: bool,

    /// Write out compiler stages: hir, llvm or all, as a comma-separated list
    #[arg(long, value_name = "STAGES", help_heading = COMPILER)]
    pub trace: Option<String>,

    /// Limit --trace hir to functions and classes whose name contains this text
    #[arg(long, value_name = "NAME", help_heading = COMPILER)]
    pub focus: Option<String>,

    /// Report the values whose type Perry could not prove, and why
    #[arg(
        long,
        value_name = "FORMAT",
        value_enum,
        num_args = 0..=1,
        default_missing_value = "text",
        help_heading = COMPILER
    )]
    pub opt_report: Option<OptReportFormat>,

    /// Write the source with the types Perry proved to this directory
    #[arg(long, value_name = "DIR", help_heading = COMPILER)]
    pub emit_types: Option<PathBuf>,

    /// Report how values are stored in the compiled code
    #[arg(long, help_heading = COMPILER)]
    pub explain_lowering: bool,

    /// Check how the compiler stores values, and compile everything again
    #[arg(long, help_heading = COMPILER)]
    pub verify_native_regions: bool,

    /// Turn off the fast reads and writes of Buffer and Uint8Array
    #[arg(long, help_heading = COMPILER)]
    pub disable_buffer_fast_path: bool,

    /// Write the list of places that a run with type feedback records
    #[arg(long, value_name = "FILE", help_heading = COMPILER)]
    pub typed_feedback_sites: Option<PathBuf>,

    /// Use the types recorded by an earlier run
    #[arg(long, value_name = "FILE", help_heading = COMPILER)]
    pub typed_feedback_profile: Option<PathBuf>,

    /// Report the calls at which the garbage collector must find live values
    #[arg(
        long,
        value_name = "FORMAT",
        value_enum,
        num_args = 0..=1,
        default_missing_value = "text",
        help_heading = COMPILER
    )]
    pub statepoint_report: Option<StatepointReportFormat>,

    /// With --facts dev, stop at this unknown value (default: 1)
    #[arg(
        long,
        value_name = "N",
        value_parser = clap::value_parser!(u64).range(1..),
        conflicts_with = "facts_list_unknown",
        help_heading = COMPILER
    )]
    pub facts_stop_at: Option<u64>,

    /// With --facts dev, list every unknown value instead of stopping
    #[arg(long, help_heading = COMPILER)]
    pub facts_list_unknown: bool,
}

// Flags of native host programs, documented in docs/src/cli/native-hosts.md.
#[derive(Args, Debug, Default)]
pub struct NativeHostArgs {
    /// Manifest of a native provider that the host links itself (repeatable)
    #[arg(long = "host-surface", value_name = "PATH", hide = true)]
    pub host_surface: Vec<PathBuf>,

    /// First class number this library may use
    #[arg(long, hide = true)]
    pub native_class_id_start: Option<u32>,

    /// End of the class numbers this library may use
    #[arg(long, hide = true)]
    pub native_class_id_limit: Option<u32>,

    /// Write the class numbers and file hashes of the build to this file
    #[arg(long, hide = true)]
    pub native_class_id_receipt: Option<PathBuf>,

    /// Compile a library as a browser script or module
    #[arg(long, value_enum, hide = true)]
    pub native_browser_code_type: Option<NativeBrowserCodeType>,

    /// Build a library that shares the object layouts of its host application
    #[arg(long, hide = true)]
    pub native_dynamic_layouts: bool,

    /// Layout rows the application keeps free for libraries built later
    #[arg(long, default_value_t = 0, hide = true)]
    pub native_layout_worker_rows: u32,

    /// How many of the rows kept free are for classes
    #[arg(long, default_value_t = 0, hide = true)]
    pub native_layout_worker_families: u32,

    /// File in which the application records the rows it keeps free
    #[arg(long, hide = true)]
    pub native_layout_bands: Option<PathBuf>,

    /// Build a Web Worker script that runs on several threads at once
    #[arg(long, hide = true)]
    pub native_worker_image: bool,
}

/// Output format for `--opt-report`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum OptReportFormat {
    Text,
    Json,
}

/// Output format for `--statepoint-report`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum StatepointReportFormat {
    Text,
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
    /// The worker threads the passes over `native_modules` run on.
    pub(crate) module_pool: super::module_pool::ModulePool,
    /// The environment part of the object keys, set once the facts pass ran.
    pub(crate) object_env: Option<super::object_cache::ObjectEnv>,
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
    /// Whether the WebAssembly host runtime is needed (codegen detected
    /// `WebAssembly.*` usage OR the user passed `--enable-wasm-runtime`).
    /// Issue #76.
    pub needs_wasm_runtime: bool,
    /// Whether this build exposes Perry's Bun compatibility namespace as the
    /// real `Bun` / `globalThis.Bun` global. Off by default.
    pub bun_platform: bool,
    /// Whether `import.meta` has Bun's `dir`, `file` and `path`.
    /// Starts in `run_pipeline::context` and is settled by
    /// `import_meta_bun_names::settle` once every module is known.
    pub import_meta_bun_names: bool,
    /// A module was lowered without those names and may have read one.
    pub import_meta_bun_names_missed: bool,
    pub native_browser_code_type: Option<perry_hir::BrowserCodeType>,
    /// Whether perry/ui module is imported (needs UI library linking).
    /// On the harmonyos target this is forced back to false after the
    /// destructive Phase-2 ArkUI harvest (see `harmonyos_index_ets`) — UI
    /// is rendered declaratively from the emitted `.ets`, not via FFIs.
    pub needs_ui: bool,
    /// Only a complete web HIR proof may discharge UI as a pattern producer.
    pub(crate) web_dom_is_closed: bool,
    /// `--target web` program that calls a `declare function`.
    #[cfg(feature = "target-wasi")]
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
    /// Sources, last wins: `perry.fastMath` in package.json → CLI
    /// `--fast-math`. Drives the per-instruction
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
    /// A module of the program installs reflect-metadata, so every module
    /// starts with the install (`lowered_program::settle`).
    pub reflect_metadata_installed: bool,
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
    /// Whether any TS module names `localeCompare` or `Collator`. Installs
    /// `perry-runtime/intl-collation` (the CLDR sorting rules, about 1 MB).
    pub uses_collation: bool,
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
    /// Some module spells `serve` as a member or key: the server of `Bun`, if
    /// the program has the `bun` module.
    pub names_serve_member: bool,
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
    /// The modules whose source loads any module by a name that is no
    /// constant, or lets a loader reach another module
    /// (`RealmTop::DynamicModule`). Read with the lowered module, as above.
    pub computed_loads: std::collections::BTreeSet<PathBuf>,
    /// What each module takes from the runtime, kept when
    /// [`Self::checks_stdlib_uses`].
    pub stdlib_uses:
        BTreeMap<PathBuf, std::collections::BTreeSet<perry_hir::stdlib_reach::StdlibUse>>,
    /// The constant program texts of those modules that need no permission.
    pub free_texts: std::collections::BTreeSet<String>,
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
    /// #303 + `docs/src/platforms/windows.md`. Ignored on non-Windows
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
    /// Strict-eval mode: the build refuses every `eval(...)` / `Function(...)`
    /// call that would run a text at run time (`perry_hir::eval_refusal`).
    /// When false (the default) the linked interpreter runs it. Sources,
    /// last wins: `perry.eval = "defer" | "error"` / `perry.strict = true` in
    /// package.json, then in perry.toml. `PERRY_ALLOW_EVAL=1`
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
    /// <binary>` (documented in docs/src/cli/security.md).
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
    /// `"sideEffects": true`, a list of globs, absent, or unparseable — treat
    /// every module as side-effectful (conservative).
    Unknown,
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
    /// Does a setting judge what modules take from the runtime?
    pub fn checks_stdlib_uses(&self) -> bool {
        self.lockdown || !self.permissions.is_empty() || !self.allowed_hosts.is_empty()
    }

    /// Does a linked native addon reach `reach`? An addon reaches what its
    /// Node-API imports reach; an open one (`World`) reaches everything.
    pub fn native_addons_reach(&self, reach: perry_runtime_manifest::NodeApiReach) -> bool {
        use perry_runtime_manifest::NodeApiReach;
        self.native_addons
            .values()
            .any(|addon| addon.reach.contains(&NodeApiReach::World) || addon.reach.contains(&reach))
    }

    /// The Node-API symbols the host links and exports: what its addons
    /// name. An open addon can look any export up at run time (`dlsym`, a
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

    /// The rest of the inventory. On Windows the host exports these names as a
    /// function that ends the program with a message: an addon can still ask
    /// for one by a name that it builds at run time.
    pub fn node_api_host_refusals(&self) -> Vec<&'static str> {
        let exports = self.node_api_host_exports();
        perry_runtime_manifest::node_api_host_symbols()
            .filter(|symbol| !self.native_addons.is_empty() && !exports.contains(symbol))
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

    /// The environment part of this build's object keys.
    pub(crate) fn object_env(&self) -> &super::object_cache::ObjectEnv {
        self.object_env
            .as_ref()
            .expect("the switches are read before the first object key")
    }

    pub fn new(project_root: PathBuf) -> Self {
        Self {
            native_modules: Default::default(),
            module_pool: Default::default(),
            object_env: None,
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
            needs_wasm_runtime: false,
            bun_platform: false,
            import_meta_bun_names: false,
            import_meta_bun_names_missed: false,
            native_browser_code_type: None,
            needs_ui: false,
            web_dom_is_closed: false,
            #[cfg(feature = "target-wasi")]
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
            reflect_metadata_installed: false,
            codegen_steps: Vec::new(),
            codegen_dir: None,
            type_checker: None,
            resolve_cache: HashMap::new(),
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
            uses_collation: false,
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
            names_serve_member: false,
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
            computed_loads: Default::default(),
            stdlib_uses: Default::default(),
            free_texts: Default::default(),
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
    /// The Node-API symbols the addon imports, or names in its text where it
    /// can look them up (`napi_*`, `node_api_*`).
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
