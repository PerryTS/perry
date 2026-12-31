//! Optional-feature usage detection (#5140 / size-optimize).
//!
//! Extracted from `collect_module_finish` to keep `collect_modules.rs`
//! under the 2000-line cap. Each block text-greps a module's lowered HIR
//! (or inspects structured fields) to flip a `ctx.uses_*` / `needs_*` gate
//! so auto-optimize links only the runtime subsystems the program can
//! actually reach. Over-matching only over-includes a subsystem (a size,
//! not a correctness, cost); the rule throughout is zero false negatives.

mod crypto_names;
mod global_object;
mod module_features;
mod module_loads;
mod module_scans;
mod native_constants;
mod process_ipc;
mod regex_members;
mod regex_unicode;
mod run_time_loads;
pub(crate) use run_time_loads::has_loader;
mod text_gates;
mod usage;

#[cfg(test)]
mod construct_only_tests;
#[cfg(test)]
mod pruning_tests;

use super::crypto_ns::module_uses_global_crypto_namespace;
use crate::commands::compile::CompilationContext;
use crate::commands::compile::pass_results::{PassResult, PassResults};
use anyhow::Result;
use computed_members::Producers;
pub(crate) use module_features::ModuleFeatures;
use module_scans::{
    imports_fs_promises_glob, module_any_expr, module_names_process_report,
    module_reads_crypto_of_global_object, module_reads_process_by_key,
    module_reads_process_by_value, module_registers_computed_process_event,
    module_uses_bigint_typed_array, module_uses_global_math, module_uses_json_format,
    module_uses_process_object, module_uses_webassembly_namespace, performance_now_calls,
    reads_global_object, stmts_any_expr,
};
use std::path::Path;
use text_gates::{
    debug_hir_names_serve_member, debug_hir_uses_bun_serve, debug_hir_uses_collation,
    debug_hir_uses_get_builtin_module, debug_hir_uses_regex, debug_hir_uses_string_normalization,
    debug_hir_uses_url_engine, debug_hir_uses_web_compression_stream, debug_hir_uses_zlib_brotli,
    debug_hir_uses_zlib_zstd, module_hir_debug,
};

#[path = "feature_detect/computed_members.rs"]
mod computed_members;

/// Does this module import a value from `"bun"` or a `"bun:*"` module, or
/// export one from there (`export * as ns from "bun"` has no import)? The
/// `Bun` global does not count: a module that also runs on Node names it
/// behind a `typeof Bun` test, which is false without `--platform bun`.
pub(crate) fn module_uses_bun(module: &perry_hir::Module) -> bool {
    let is_bun = |source: &str| source == "bun" || source.starts_with("bun:");
    module
        .imports
        .iter()
        .any(|import| !import.type_only && !import.runtime_erased && is_bun(&import.source))
        || module
            .exports
            .iter()
            .filter_map(crate::commands::compile::import_cycles::export_source)
            .any(is_bun)
}

/// Select features after CJS open arms have been resolved, retaining the full
/// graph for the detector's imported-enum and other producer facts.
///
/// A namespace pair (`NamespacePatched(ns) ? globalThis.<ns>.<m>(..) :
/// <intrinsic>`, the facts lowering of a direct namespace call) is read as
/// its intrinsic arm, the HIR the call has without the pair: the generic arm
/// exists only until the pick, and its `globalThis.<ns>` member read would
/// select the Proxy / JSON / Reflect namespaces for every program. Where the
/// pick keeps a generic call, [`detect_kept_generic_calls`] scans the picked
/// module again, so the selected features are those of the final HIR.
pub(crate) fn detect_program_optional_feature_usage(ctx: &mut CompilationContext) -> Result<()> {
    let modules = std::mem::take(&mut ctx.native_modules);
    let kept = ctx.pass_results.clone();
    let kept = kept.as_deref().map(|results| &results.features);
    let producers = Producers::of(&modules);
    for (path, module) in &modules {
        // A native-browser program links no perry-stdlib.
        if ctx.native_browser_code_type.is_none()
            && ((ctx.possible_events_loads.contains(path) && has_loader(module))
                || module_reads_process_by_key(module))
        {
            ctx.needs_stdlib = true;
            ctx.native_module_imports.insert("events".to_string());
        }
        features_of(ctx, kept, path, module, &producers, intrinsic_view)?;
    }
    if let Some(kept) = kept {
        kept.finish("features", |path| modules.contains_key(path));
    }
    ctx.native_modules = modules;
    Ok(())
}

/// The features of one module of `producers`' program, added to `ctx`: from
/// the build before when the module and every answer about another module are
/// what they were. The detector reads `view_of` the module where it has one.
fn features_of(
    ctx: &mut CompilationContext,
    kept: Option<&FeaturePass>,
    path: &Path,
    module: &perry_hir::Module,
    producers: &Producers<'_>,
    view_of: impl FnOnce(&perry_hir::Module) -> Option<perry_hir::Module>,
) -> Result<()> {
    let globals_are_perrys = ctx.native_browser_code_type.is_none();
    let detect = || {
        let view = view_of(module);
        let view = view.as_ref().unwrap_or(module);
        let computed = computed_members::scan(view, producers);
        module_features(view, computed, globals_are_perrys)
    };
    let features = match kept {
        None => detect(),
        Some(kept) => kept.result(
            path,
            // Which calls share a position is part of the hash (a feature
            // counts calls by position); the positions are not, nor are the
            // tools. No feature but `declares_tools`, which `add_to` reads,
            // comes from those.
            (
                perry_hir::stable_hash::identify_module(module).0,
                globals_are_perrys,
            ),
            |asked| producers.answer_again(asked),
            || {
                producers.begin_module();
                let result = detect();
                Ok(PassResult {
                    questions: producers.asked(),
                    result,
                })
            },
        )?,
    };
    features.add_to(ctx, module);
    Ok(())
}

/// The features of each module with what they rest on: the module's content
/// and whose globals it reads, and what it asked about the enums it imports.
pub(crate) type FeaturePass =
    PassResults<(u64, bool), computed_members::EnumAnswers, ModuleFeatures>;

/// `module` with every namespace pair replaced by its intrinsic arm, or None
/// when it holds no pair.
fn intrinsic_view(module: &perry_hir::Module) -> Option<perry_hir::Module> {
    fn pair(expr: &perry_hir::Expr) -> bool {
        match expr {
            perry_hir::Expr::NamespacePatched(_) => return true,
            perry_hir::Expr::Closure { body, .. } if stmts_any_expr(body, &mut pair) => {
                return true;
            }
            _ => {}
        }
        let mut found = false;
        perry_hir::walker::walk_expr_children(expr, &mut |child| found = found || pair(child));
        found
    }
    if !module_any_expr(module, &mut pair) {
        return None;
    }
    let mut view = module.clone();
    perry_hir::namespace_pairs::take_intrinsic_arms(&mut view);
    Some(view)
}

/// After the namespace pairs are picked: scan again each module of `paths`
/// (those whose pick kept a generic call, or that still hold pairs), adding
/// the features its final HIR selects. Every gate only turns a feature on,
/// so the result is the union of the pre-pick view and the final HIR.
pub(crate) fn detect_kept_generic_calls(
    ctx: &mut CompilationContext,
    paths: &[std::path::PathBuf],
) -> Result<()> {
    if paths.is_empty() {
        return Ok(());
    }
    let modules = std::mem::take(&mut ctx.native_modules);
    let kept = ctx.pass_results.clone();
    let kept = kept.as_deref().map(|results| &results.final_features);
    let producers = Producers::of(&modules);
    for path in paths {
        if let Some(module) = modules.get(path) {
            features_of(ctx, kept, path, module, &producers, |_| None)?;
        }
    }
    if let Some(kept) = kept {
        kept.finish("features of generic calls", |path| {
            modules.contains_key(path)
        });
    }
    ctx.native_modules = modules;
    Ok(())
}

/// The runtime-only modules that hand a program Dates it need not name: a
/// `Stats`, a deserialized value. `native_module_imports` never lists them.
const DATE_MODULES: &[&str] = &["fs", "fs/promises", "v8"];

/// The modules that hand a program Buffers it need not name.
const BYTE_MODULES: &[&str] = &[
    "buffer",
    "fs",
    "fs/promises",
    "crypto",
    "v8",
    "http",
    "http2",
    "https",
    "net",
    "tls",
    "dgram",
    "worker_threads",
    "child_process",
    "process",
    "os",
    "bun",
    "bun:jsc",
    "bun:ffi",
    "sqlite",
    "perry/thread",
    // Compressed output, byte-mode stream chunks, StringDecoder lastChar,
    // WebSocket messages, BLOB columns.
    "zlib",
    "stream",
    "stream/consumers",
    "string_decoder",
    "ws",
    "bun:sqlite",
    // Well-known providers whose code is not in this repo.
    "pg",
    "mysql2",
    "mysql2/promise",
    "tursodb",
    "iroh",
    // tty.ReadStream reads.
    "tty",
];

/// The modules this one re-exports whole (`export * [as ns] from "node:fs"`),
/// without `node:`. A re-export of single names is an import too; these are not.
fn star_exports(hir_module: &perry_hir::Module) -> impl Iterator<Item = &str> {
    hir_module.exports.iter().filter_map(|export| match export {
        perry_hir::Export::ExportAll { source }
        | perry_hir::Export::NamespaceReExport { source, .. } => {
            Some(source.strip_prefix("node:").unwrap_or(source))
        }
        _ => None,
    })
}

fn imports_create_require(hir_module: &perry_hir::Module) -> bool {
    hir_module.imports.iter().any(|import| {
        !import.type_only
            && !import.runtime_erased
            && import
                .source
                .strip_prefix("node:")
                .unwrap_or(&import.source)
                == "module"
            && import.specifiers.iter().any(|specifier| {
                matches!(
                    specifier,
                    perry_hir::ImportSpecifier::Named { imported, .. }
                        if imported == "createRequire"
                )
            })
    })
}

/// The globals perry-stdlib's `web-fetch` implements.
const FETCH_GLOBALS: [&str; 7] = [
    "Headers", "Request", "Response", "Blob", "File", "FormData", "fetch",
];

/// Inspect one lowered module using the producers already collected in ctx.
#[cfg(test)]
pub(super) fn detect_optional_feature_usage(
    ctx: &mut CompilationContext,
    hir_module: &perry_hir::Module,
) {
    let computed = computed_members::scan(hir_module, &Producers::of(&ctx.native_modules));
    let globals_are_perrys = ctx.native_browser_code_type.is_none();
    module_features(hir_module, computed, globals_are_perrys).add_to(ctx, hir_module);
}

/// What one module selects by itself. A native-browser program runs in the
/// host's realm: every bare global (fetch, Headers, Request, Response, Blob,
/// File, FormData, BroadcastChannel, crypto, the Web Streams constructors) is
/// the window's own member, which native-host lowering reads and constructs
/// through the realm (`native_host::global_reference`), and the embedder links
/// perry-runtime only. A global's name selects no perry-stdlib feature there;
/// Perry's implementations exist only in Perry's realm (`globals_are_perrys`).
/// A perry-stdlib symbol codegen would still emit is named by the provider
/// check (`perry_codegen::providers`), which rejects the compile.
fn module_features(
    hir_module: &perry_hir::Module,
    computed: computed_members::Capabilities,
    globals_are_perrys: bool,
) -> ModuleFeatures {
    let mut found = ModuleFeatures::default();
    // #11121: ONE token corpus for every text-grep gate below, and it covers
    // all three places lowered code lives. Class methods, accessors, static
    // blocks and field initializers are stored under `classes`, NOT in
    // `functions`; each gate used to build its own `init`+`functions` string
    // and a few had been patched one at a time to add `classes` (fetch, wasm,
    // zlib, regex, Math, diagnostics, …). The rest still missed a use inside a
    // class body — `new node_url_1.URL(url)` in `@redis/client`'s
    // `static parseURL` left `global-url` off, so the dynamic-construct
    // dispatcher's `URL` arm was compiled out and the "URL" it built failed
    // every `URL.prototype` brand check. Building the corpus once removes that
    // false-negative class for every gate at once (the rule is zero false
    // negatives; including more HIR can only over-include a feature).
    let hir_debug = module_hir_debug(hir_module);
    let unicode_producer = regex_unicode::needed(hir_module);
    log::debug!(
        "regex Unicode selection in {}: producer={unicode_producer}, opaque_members={}",
        hir_module.name,
        computed.opaque_members
    );
    found.uses_regex_unicode |= unicode_producer;
    // A route that may hand a pattern to the compiler needs the engine too:
    // `String.prototype.match` read through a run-time key, `.call` on it or
    // `super.match` leaves no regex token for the gate below (#16108).
    found.uses_regex |= unicode_producer;
    found.reaches_node_module_by_value |= global_object::may_escape(hir_module)
        || native_constants::module_loader_reached(hir_module)
        || module_reads_process_by_value(hir_module);
    // The global `crypto` object resolves its members by name through
    // perry-stdlib's crypto install (`link_stage/runtime_installs.rs`).
    found.crypto_names_open |= crypto_names::module_reads_global_crypto(hir_module)
        || global_object::may_escape(hir_module);
    // A global object used as a value reaches `Temporal`, `process.report` and
    // the rest by a run-time key. That reach is recorded apart from the
    // `uses_*` flags, which stay static uses, so that
    // `perry.dynamicCode.exclude` can leave it out.
    found.global_object_escapes |= global_object::may_escape(hir_module);
    found.has_opaque_imports |= global_object::has_opaque_imports(hir_module);
    found.uses_promises |= [
        "Promise",
        "is_async: true",
        "was_plain_async: true",
        "Await(",
        "fromAsync",
        "DynamicImport",
        "AsyncDisposableStack",
        "disposeAsync",
        "timers/promises",
    ]
    .iter()
    .any(|name| hir_debug.contains(name))
        // A named import lowers to a bare `ExternFuncRef`: no module name.
        || hir_module
            .imports
            .iter()
            .any(|import| import.source.ends_with("/promises"));
    found.uses_iterators |= [
        "is_generator: true",
        "ArrayEntries",
        "ArrayKeys",
        "ArrayValues",
        "MapEntries",
        "MapKeys",
        "MapValues",
        "SetValues",
        "SearchParams",
        "MatchAll",
        "Iterator",
        "\"values\"",
        "\"keys\"",
        "\"entries\"",
        "\"matchAll\"",
        "\"iterator\"",
        "\"@@iterator\"",
    ]
    .iter()
    .any(|name| hir_debug.contains(name));
    // The names `dispatch_string` answers, as member names, and the reflections
    // that hand out `String.prototype`'s functions without naming them.
    // `toString` and `valueOf` need no dispatch.
    found.uses_string_methods |= "at charAt charCodeAt codePointAt slice match matchAll search \
        concat indexOf includes lastIndexOf startsWith endsWith toUpperCase toLowerCase trim \
        trimStart trimLeft trimEnd trimRight substring substr toLocaleLowerCase \
        toLocaleUpperCase repeat split replace replaceAll padStart padEnd normalize \
        localeCompare isWellFormed toWellFormed big blink bold fixed italics small strike sub \
        sup anchor link fontcolor fontsize prototype __proto__"
        .split_whitespace()
        .any(|name| hir_debug.contains(&format!("\"{name}\"")))
        || [
            "ReflectGet",
            "ObjectGetPrototypeOf",
            "getOwnPropertyDescriptor",
        ]
        .iter()
        .any(|name| hir_debug.contains(name));
    found.uses_collections |= [
        "MapNew",
        "SetNew",
        "WeakMap",
        "WeakSet",
        "WeakRef",
        "FinalizationRegistry",
        "MapGroupBy",
        "\"Map\"",
        "\"Set\"",
    ]
    .iter()
    .any(|name| hir_debug.contains(name));
    // A direct `Object.keys(x)` lowers to its own operation. The function
    // itself is read from the global, or from an object's `constructor`.
    found.uses_object_statics |= names_outside_patched_guard(&hir_debug, "Object")
        // Every class declares a function whose `name` is "constructor".
        || hir_debug
            .match_indices("\"constructor\"")
            .any(|(at, _)| !hir_debug[..at].ends_with(" name: "))
        || hir_debug.contains("ObjectGetPrototypeOf")
        || hir_debug.contains("OwnPropertyDescriptor");
    let loads_module = |modules: &[&str]| {
        hir_module.imports.iter().any(|import| {
            !import.type_only
                && modules.contains(
                    &import
                        .source
                        .strip_prefix("node:")
                        .unwrap_or(&import.source),
                )
        })
        || star_exports(hir_module).any(|source| modules.contains(&source))
        // `createRequire(..)("child_process")` names the module in the call.
        || (imports_create_require(hir_module)
            && modules.iter().any(|name| {
                hir_debug.contains(&format!("String(\"{name}\")"))
                    || hir_debug.contains(&format!("String(\"node:{name}\")"))
            }))
    };
    found.uses_typedarray |= global_object::may_escape(hir_module)
        || [
            "TypedArray",
            "Uint8Array",
            "Uint8ClampedArray",
            "Int8Array",
            "Uint16Array",
            "Int16Array",
            "Uint32Array",
            "Int32Array",
            "Float16Array",
            "Float32Array",
            "Float64Array",
            "BigInt64Array",
            "BigUint64Array",
            "ArrayBuffer",
            "DataView",
            "Buffer",
            "TextEncoder",
            "NativeMemory",
            // `memory.buffer` is an ArrayBuffer.
            "WebAssembly",
            "ProcessStdin",
            // The embedded-file read of `perry` returns a Buffer.
            "readEmbedded",
        ]
        .iter()
        .any(|name| hir_debug.contains(name))
        || loads_module(BYTE_MODULES);
    found.uses_event_target |= global_object::may_escape(hir_module)
        || [
            "Event",
            "CustomEvent",
            "EventTarget",
            "DOMException",
            "AbortSignal",
            "AbortController",
            "transferableAbortController",
            "MessageEvent",
            "CloseEvent",
            "ProgressEvent",
            "ErrorEvent",
            "WebSocket",
            "EventSource",
            "Request",
            "Worker",
            "navigator",
        ]
        .iter()
        .any(|name| hir_debug.contains(&format!("\"{name}\"")))
        || hir_module.imports.iter().any(|import| {
            !import.type_only
                && matches!(
                    import
                        .source
                        .strip_prefix("node:")
                        .unwrap_or(&import.source),
                    "perf_hooks" | "crypto" | "worker_threads" | "undici" | "bun" | "perry/thread"
                )
        });
    found.uses_navigator |= global_object::may_escape(hir_module)
        || ["navigator", "Navigator"]
            .iter()
            .any(|name| hir_debug.contains(&format!("\"{name}\"")));
    found.uses_messaging |= global_object::may_escape(hir_module)
        || hir_debug.contains(r#""worker_threads""#)
        || hir_module.imports.iter().any(|import| {
            !import.type_only
                && import
                    .source
                    .strip_prefix("node:")
                    .unwrap_or(&import.source)
                    == "worker_threads"
        })
        || ["MessageChannel", "MessagePort", "BroadcastChannel"]
            .iter()
            .any(|name| hir_debug.contains(name));
    // The global `BroadcastChannel` reaches other channels of its name only
    // through the stdlib's channel registry (`worker_threads::broadcast_channel`,
    // registered by the stdlib's init): without the stdlib its runtime object
    // has no transport, and `postMessage` delivered nothing.
    found.needs_stdlib |= globals_are_perrys && hir_debug.contains(r#""BroadcastChannel""#);
    found.reaches_process_stdio |= perry_hir::stdio_reach::reaches_stdio_value(hir_module);
    perry_hir::for_each_module_expr(hir_module, &mut |expr| {
        found.reads_console_or_process_member |= matches!(expr,
            perry_hir::Expr::PropertyGet { object, property, .. }
                if matches!(property.as_str(), "process" | "console")
                    && !matches!(object.as_ref(), perry_hir::Expr::GlobalGet(_)));
    });
    found.uses_os |= global_object::may_escape(hir_module)
        || hir_debug
            .as_bytes()
            .windows(3)
            .any(|word| &word[..2] == b"Os" && word[2].is_ascii_uppercase())
        || hir_module.imports.iter().any(|import| {
            !import.type_only
                && !import.runtime_erased
                && matches!(
                    import
                        .source
                        .strip_prefix("node:")
                        .unwrap_or(&import.source),
                    "os" | "process"
                        | "tty"
                        | "readline"
                        | "readline/promises"
                        | "repl"
                        | "node-pty"
                        | "@lydell/node-pty"
                        | "bun-pty"
                )
        })
        || [
            "ProcessOn",
            "ProcessOnce",
            "ProcessStdin",
            "ProcessStdout",
            "ProcessStderr",
            "ProcessKill",
            "ProcessEmit",
            "ProcessFinalization",
        ]
        .iter()
        .any(|name| hir_debug.contains(name))
        || module_uses_process_object(hir_module);
    // `performance.now()` alone names only the clock; any other mention of
    // `performance` (a value read, another member, a write, a string key) or
    // of `Performance` can observe or replace the object's members.
    let performance_now_sites = performance_now_calls(hir_module);
    let performance_beyond_now = hir_debug.matches(r#""performance""#).count()
        > performance_now_sites
        || hir_debug.contains(r#""Performance""#);
    found.uses_performance_now |= performance_now_sites > 0;
    found.uses_perf_hooks |= global_object::may_escape(hir_module)
        || performance_beyond_now
        || hir_debug.contains(r#""perf_hooks""#);
    // The legacy locale-string node also represents ordinary numbers.
    let date_debug = hir_debug.replace("DateToLocaleString(", "ToLocaleString(");
    let date_named = hir_debug.contains(r#""Date""#)
        || date_debug
            .as_bytes()
            .windows(5)
            .any(|w| &w[..4] == b"Date" && w[4].is_ascii_uppercase());
    found.uses_date_named |= date_named;
    found.uses_date |=
        global_object::may_escape(hir_module) || date_named || loads_module(DATE_MODULES);
    found.uses_turnloop |= hir_debug.contains(r#""perry/thread""#);
    found.uses_thread_codec |= global_object::may_escape(hir_module)
        || performance_beyond_now
        || [
            "AtomicsWaitAsync",
            "StructuredClone",
            "structuredClone",
            "perry/thread",
            "MessageChannel",
            "MessagePort",
            "BroadcastChannel",
            // A pod is copied through the codec where it becomes a JS value.
            "PerryPod",
        ]
        .iter()
        .any(|name| hir_debug.contains(name));
    found.uses_json_format |= module_uses_json_format(hir_module);
    found.uses_dynamic_native_constants |= native_constants::may_escape(hir_module);
    found.loads_builtins_by_value |= module_loads::by_value(hir_module);
    // `process[k]` may read `getBuiltinModule`, which then loads any builtin.
    if module_reads_process_by_key(hir_module) {
        found.uses_get_builtin_module = true;
        found.loads_builtins_by_value = true;
    }
    // A global object used as a value reaches every global by a runtime key
    // (`globalThis[k]`), so every namespace and web member table the realm
    // holds must be complete: the same reach as a dynamic-code site. Without
    // its feature a namespace is born tag-only (`Math` with no members).
    if global_object::may_escape(hir_module) {
        found.uses_global_math = true;
        found.uses_global_json = true;
        found.uses_global_reflect = true;
        found.uses_global_atomics = true;
        found.uses_global_url = true;
        found.uses_global_text = true;
        found.uses_global_websocket = true;
        found.uses_global_webcrypto = true;
        found.uses_global_webfetch = true;
    }
    if hir_debug.contains("Proxy")
        || reads_global_object(&hir_debug)
        || hir_debug.contains("property: \"globalThis\"")
    {
        found.uses_proxy = true;
    }
    // Literals, constructors, BigInt views and value-form builtin references.
    // An escaped global object can obtain the constructor through a runtime key.
    if hir_debug.contains("BigInt")
        || hir_debug.contains("Bigint")
        || hir_debug.contains("bigint")
        || hir_debug.contains("Buffer")
        || hir_debug.contains("BigUint64")
        // The name that the methods of a Buffer have: `readBigUInt64LE`.
        || hir_debug.contains("BigUInt64")
        // `hrtime[k]()` can be `hrtime.bigint()`.
        || (computed.opaque_members && hir_debug.contains("hrtime"))
        || hir_debug.contains("GlobalThisExpr")
        || module_uses_bigint_typed_array(hir_module)
        || hir_debug.contains("property: \"globalThis\"")
        // `u64` and `i64` of `perry/native`, as a field type or a conversion.
        || hir_debug.contains("PerryBig")
        || (hir_debug.contains(r#""perry/native""#)
            && [r#""u64""#, r#""i64""#].iter().any(|name| hir_debug.contains(name)))
    {
        found.uses_bigint = true;
    }
    if hir_module.imports.iter().any(|import| {
        !import.type_only
            && !import.runtime_erased
            && matches!(
                import
                    .source
                    .strip_prefix("node:")
                    .unwrap_or(&import.source),
                "v8" | "worker_threads"
                    | "child_process"
                    | "fs"
                    | "fs/promises"
                    | "os"
                    | "perf_hooks"
                    | "bun"
                    | "bun:ffi"
            )
    }) || [
        "v8",
        "worker_threads",
        "child_process",
        "fs",
        "fs/promises",
        "os",
        "perf_hooks",
        "bun",
        "bun:ffi",
    ]
    .iter()
    .any(|name| {
        hir_debug.contains(&format!(r#"module: "{name}""#))
            || hir_debug.contains(&format!(r#"NativeModuleRef("{name}")"#))
    }) {
        found.uses_bigint = true;
    }
    // `process[key]` can name `report`: a read of `process` under a run-time
    // key, or `process` used as a value, which any code may then index. An
    // opaque key on another object cannot reach it.
    if module_reads_process_by_value(hir_module) {
        found
            .reached_by_run_time_key
            .insert(super::super::dynamic_code::DynamicGroup::Diagnostics);
    }
    found.uses_date_computed_member_keys |= computed.date_members;
    found.uses_computed_member_keys |= computed.opaque_members;
    found.uses_file_handle_capability |= computed.file_handles;
    found.uses_bun_file_capability |= computed.bun_files;
    found.uses_json_engine |= computed.json_members;

    for module in star_exports(hir_module) {
        if perry_hir::is_node_builtin_module(module) && perry_hir::requires_stdlib(module) {
            found.needs_stdlib = true;
            found.native_module_imports.insert(module.to_string());
        }
    }

    // Web Streams constructors, `toWeb`, FileHandle.readableWebStream and the streams of
    // openAsBlob's and getAssetAsBlob's blobs call the stdlib factories. Select them when an API is named, including extracted
    // methods and uses in class/function bodies, rather than for every
    // fs/promises import. The FileHandle reaches the factory through its slot.
    if globals_are_perrys
        && [
            "CompressionStream",
            "DecompressionStream",
            "TextEncoderStream",
            "TextDecoderStream",
            "readableWebStream",
            "\"toWeb\"",
            "openAsBlob",
            "getAssetAsBlob",
        ]
        .iter()
        .any(|name| hir_debug.contains(name))
    {
        found.needs_stdlib = true;
        found.native_module_imports.insert("stream/web".to_string());
    }

    // `this` of a sloppy function, or a call folded to the global object: the
    // scan of the AST (`realm_reach::scan`) does not see a member read off it.
    let global_object_as_this = hir_debug.contains("GlobalThisExpr")
        || (hir_debug.contains("This")
            && (!hir_module.init_is_strict || hir_debug.contains("is_strict: false")));

    // Detect fetch() usage — js_fetch_with_options lives in perry-stdlib
    if hir_module.uses_fetch && globals_are_perrys {
        found.needs_stdlib = true;
        found.uses_fetch = true;
    }

    // Robust fallback for fetch detection. The ~30 `found.uses_fetch` set-sites in
    // perry-hir lowering are shape-specific; a minified bundle's `new Headers()`
    // / `new Request()` / `fetch(...)` can reach codegen as `Expr::New { class_name:
    // "Headers" }` / a `Fetch*` variant (codegen dispatches those to
    // `js_headers_new` / `js_request_new` / `js_fetch_with_options`) WITHOUT having
    // hit any set-site, leaving `hir_module.uses_fetch` false. The perry-stdlib
    // `web-fetch` feature is then stripped, only the no-op runtime stub remains, and
    // it returns garbage the caller derefs -> SIGSEGV in `js_object_get_class_id`.
    // Mirror the EventEmitter / URL token-grep below: scan the final HIR for the
    // fetch web-platform constructors + the dedicated fetch call variants. Over-
    // matching only over-links `web-fetch` (a size cost); the rule is zero false
    // negatives.
    // A name the program binds itself is not the global: `add_to` drops the
    // names that no module reads as one.
    found.constructs_global_webfetch_class = FETCH_GLOBALS
        .iter()
        .any(|name| hir_debug.contains(&format!("class_name: \"{name}\"")));
    if globals_are_perrys
        && (hir_debug.contains("FetchGetWithAuth")
            || hir_debug.contains("FetchPostWithAuth")
            || (found.constructs_global_webfetch_class && global_object_as_this))
    {
        found.needs_stdlib = true;
        found.uses_fetch = true;
    }
    // Issue #76 — auto-link the wasmi host runtime when any module
    // references `WebAssembly.*`. Without this the user has to remember
    // `--enable-wasm-runtime`; with it the flag is only needed when they
    // want to override the auto-detection (e.g. force-link for plugins
    // they'll dlopen later).
    if hir_module.uses_webassembly {
        found.needs_wasm_runtime = true;
    }

    // Namespace values and aliases need the host too, but an unrelated field
    // such as vm.measureMemory().WebAssembly must not require that archive.
    if !found.needs_wasm_runtime
        && hir_debug.contains("\"WebAssembly\"")
        && module_uses_webassembly_namespace(hir_module)
    {
        found.needs_wasm_runtime = true;
    }

    // Detect crypto.* builtin usage (randomBytes/randomUUID/sha256/md5 used
    // without `import crypto`). The runtime symbols live behind the
    // perry-stdlib `crypto` Cargo feature, so we need to flip that on for
    // auto-optimize. Text-grep the serialized Debug form for the established
    // dedicated HIR variants. The global WebCrypto namespace path below uses
    // a structured walk because it is an ordinary `PropertyGet`.
    {
        let uses_global_crypto_namespace = module_uses_global_crypto_namespace(hir_module);
        // The runtime answers `getRandomValues` on the global object itself.
        // Packages read `globalThis.crypto` for that alone, so the read needs
        // the library only in a program that names a member living there. The
        // two may be in different modules: `ModuleFeatures::add_to` joins them.
        found.reads_global_object_crypto |= module_reads_crypto_of_global_object(hir_module);
        found.names_crypto_library_member |=
            hir_debug.contains("\"subtle\"") || hir_debug.contains("\"randomUUID\"");
        if globals_are_perrys
            && (hir_debug.contains("CryptoRandomBytes")
            || hir_debug.contains("CryptoRandomUUID")
            || hir_debug.contains("CryptoSha256")
            || hir_debug.contains("CryptoMd5")
            // Web Crypto API (issue #561). The four WebCrypto* HIR
            // variants lower to extern calls into perry-stdlib's
            // webcrypto module, gated behind the `crypto` feature.
            // Without flipping the gate, auto-optimize would build
            // perry-stdlib without `crypto` and link would fail with
            // "_js_webcrypto_digest" undefined.
            || hir_debug.contains("WebCryptoDigest")
            || hir_debug.contains("WebCryptoImportKey")
            || hir_debug.contains("WebCryptoSign")
            || hir_debug.contains("WebCryptoVerify")
            || hir_debug.contains("WebCryptoEncrypt")
            || hir_debug.contains("WebCryptoDecrypt")
            || hir_debug.contains("WebCryptoGenerateKey")
            || hir_debug.contains("WebCryptoWrapKey")
            || hir_debug.contains("WebCryptoUnwrapKey")
            // `globalThis.crypto` / bare `crypto` now materializes the
            // WebCrypto singleton. Its `randomUUID` property dispatches
            // through perry-stdlib's crypto bridge when called via a
            // runtime property read rather than the direct HIR variant.
            || uses_global_crypto_namespace)
        {
            found.needs_stdlib = true;
            found.uses_crypto_builtins = true;
        }
    }

    // zlib per-codec cherry-pick: flag Brotli / zstd API usage so
    // `build_optimized_libs` can add `compression-brotli` /
    // `compression-zstd` on top of the `compression-gzip` base that a
    // `node:zlib` import selects. Scan classes too — a codec call inside a
    // static method body must not be stripped from an auto-optimized build.
    {
        if debug_hir_uses_zlib_brotli(&hir_debug) {
            found.uses_zlib_brotli = true;
        }
        if debug_hir_uses_zlib_zstd(&hir_debug) {
            found.uses_zlib_zstd = true;
        }
        if debug_hir_uses_web_compression_stream(&hir_debug) {
            found.uses_web_compression_stream = true;
        }
    }

    // Detect whether this module needs the regex engine. The engine
    // (Perex) is gated behind `perry-runtime/
    // regex-engine` and the RegExp object's identity/display layer stays
    // always-compiled, so a program that can never produce a RegExp at
    // runtime links none of the matching machinery. A regex value can only
    // exist if a regex literal / `RegExp` was evaluated, OR a regex-coercing
    // string method (`.match`/`.matchAll`/`.search`, which build a RegExp from
    // even a string arg per spec) ran, OR a glob API was used (the runtime
    // compiles globs to regexes internally). We grep the serialized Debug form
    // for the unambiguous HIR variant tokens and inspect receivers for
    // generic string-method property reads. Over-matching only over-includes
    // the engine (a size, not a correctness, cost). Deferred dynamic code
    // separately retains the engine and Unicode tables in optimized_libs.
    {
        // Class methods and static initializers live under `classes`, not in
        // `functions`; `hir_debug` includes them so a regex/glob use there
        // cannot be stripped from an auto-optimized build.
        // A named import lowers to an `ExternFuncRef` that carries only its
        // local binding name. Use the structured import record for provenance
        // instead of treating every unrelated external named `glob` as
        // `node:fs/promises.glob`.
        let receives_regexp = hir_module.imports.iter().any(|import| {
            !import.type_only
                && !import.runtime_erased
                && matches!(
                    import
                        .source
                        .strip_prefix("node:")
                        .unwrap_or(&import.source),
                    "v8" | "worker_threads"
                )
        });
        if debug_hir_uses_regex(&hir_debug)
            || regex_members::needed(hir_module)
            || imports_fs_promises_glob(hir_module)
            || receives_regexp
        {
            found.uses_regex = true;
        }
    }

    // Detect TC39 `Temporal.*` usage. The engine (`temporal_rs` + transitive
    // tz/calendar deps, ~580 KB) is gated behind `perry-runtime/temporal`;
    // the Temporal cell's identity layer stays always-compiled, so a program
    // that never touches `Temporal` links none of the date-math machinery.
    // `Temporal` is a global namespace (like `Intl`/`Math`): accessing it (even
    // when aliased, e.g. `const now = Temporal.Now`) materializes a
    // `PropertyGet { property: "Temporal" }`, so we match that exact token
    // rather than a bare `"Temporal"` substring — the latter also fires on
    // user identifiers like `myTemporal` / `temporalLog`, spuriously enabling
    // the engine and undercutting the size win. JS `Date` is a separate impl.
    {
        if hir_debug.contains("property: \"Temporal\"")
            || hir_debug.contains("\"toTemporalInstant\"")
        {
            found.uses_temporal = true;
        }
        // `Reflect.get(globalThis, "Temporal")` names the global by a literal
        // through an escaped global object: a static use, not run-time reach.
        // (`Intl` and the URL family already match their quoted names above.)
        if global_object::may_escape(hir_module) && hir_debug.contains("String(\"Temporal\")") {
            found.uses_temporal = true;
        }
    }

    // #5140 — detect native `EventEmitter` construction. The `EventEmitter`
    // builtin-new path (`new EventEmitter()` / `EventEmitterAsyncResource`,
    // routed by the local binding NAME — so it fires for `eventemitter3`'s
    // default export too, not only `node:events`) builds the runtime's
    // ordinary-object emitter; such a program also gets the `events.*`
    // module helpers. Match the lowered `Expr::New` token.
    {
        if hir_debug.contains("class_name: \"EventEmitter\"")
            || hir_debug.contains("class_name: \"EventEmitterAsyncResource\"")
        {
            found.uses_event_emitter = true;
            // Treat native EventEmitter use exactly like a `node:events` import
            // so the `bundled-events` module helpers are linked. Idempotent —
            // a set.
            found.native_module_imports.insert("events".to_string());
        }
    }

    {
        // Bare `Bun.*` calls have no import declaration. Lowering gives them
        // the same `module: "bun"` marker as imported calls; retain it so the
        // optimized runtime includes #9600's utility backends.
        if hir_debug.contains("module: \"bun\"") || hir_debug.contains("NativeModuleRef(\"bun\")") {
            found.native_module_imports.insert("bun".to_string());
        }
        // #16579: `Bun.serve` runs on perry-ext-http's node:http server, whose
        // requests and responses are born from the http module's constructor
        // bags. Treat it as a `node:http` import so the entry prologue calls
        // `js_ext_http_nm_install`, which installs them.
        if debug_hir_uses_bun_serve(&hir_debug) {
            found.native_module_imports.insert("http".to_string());
        }
        found.names_serve_member = debug_hir_names_serve_member(&hir_debug);
    }

    // A timer, abort deadline or agent can wait without a native-module import.
    if [
        "setTimeout",
        "setInterval",
        "setImmediate",
        "timeout",
        "Worker",
        "MessageChannel",
        "MessagePort",
    ]
    .iter()
    .any(|name| hir_debug.contains(name))
    {
        found.uses_turnloop = true;
    }
    // Runtime-only imports do not enter native_module_imports.
    if [
        "net",
        "tls",
        "http",
        "https",
        "http2",
        "dgram",
        "dns",
        "fs",
        "fs/promises",
        "child_process",
        "worker_threads",
        "bun",
        "crypto",
        "zlib",
    ]
    .iter()
    .any(|name| {
        hir_debug.contains(&format!(r#"module: "{name}""#))
            || hir_debug.contains(&format!(r#"NativeModuleRef("{name}")"#))
    }) {
        found.uses_turnloop = true;
    }

    // Detect WHATWG URL API usage. The `url`+`idna` host-canonicalization
    // engine (~195 KB) is gated behind `perry-runtime/url-engine`; Perry's URL
    // parsing is otherwise hand-rolled, so a program with no URL API links none
    // of it. Web `URL`/`URLPattern`/`URLSearchParams` lower to dedicated `Url*`
    // HIR variants (always `Url` + an uppercase letter, e.g. `UrlNew`,
    // `UrlSet…`, `UrlSearchParams…`); `node:url` lowers to a
    // `NativeMethodCall { module: "url", … }`. We match those exact tokens
    // instead of a bare `"Url"`/`"URL"` substring, which would also fire on
    // common camelCase identifiers like `baseUrl` / `imageUrl` and spuriously
    // link the engine. Over-matching within the URL family (e.g. enabling for a
    // URLSearchParams-only program that doesn't strictly need the host parser)
    // is a benign size cost; the rule is zero false negatives.
    if debug_hir_uses_url_engine(&hir_debug) {
        found.uses_url = true;
    }

    // Detect `String.prototype.normalize` / `localeCompare` / `Intl.Collator`
    // (all need `unicode-normalization`, ~113 KB) and `Intl.Segmenter` (gates
    // `unicode-segmentation`, ~73 KB).
    // `normalize` lowers to a node carrying the name as a `property`.
    // `Segmenter` and `DisplayNames` match the quoted name anywhere, so a
    // computed key (`Intl[k]`, `Reflect.get(Intl, "DisplayNames")`) or a
    // destructured binding selects the install too. `Intl.DisplayNames` also
    // matches inside a longer string: the text of a `new Function` body.
    {
        if debug_hir_uses_string_normalization(&hir_debug) {
            found.uses_string_normalize = true;
        }
        if debug_hir_uses_collation(&hir_debug) {
            found.uses_collation = true;
        }
        if hir_debug.contains("\"Segmenter\"") {
            found.uses_intl_segmenter = true;
        }
        if hir_debug.contains("\"DisplayNames\"") || hir_debug.contains("Intl.DisplayNames") {
            found.uses_intl_display_names = true;
        }
        // `Intl.*` namespace surface (~219 KB). Every `Intl.X` access lowers
        // with `Intl` as a property/identifier token, and the locale-aware
        // prototype methods below can hand back Intl-formatted output, so any
        // of them enables the namespace. Deliberately over-approximate — a
        // missed detection leaves `Intl.NumberFormat` undefined at runtime,
        // so err toward enabling (same contract as `temporal`).
        // `localeCompare` is deliberately NOT a trigger: it returns a number,
        // and its runtime path (`string/compare.rs` + the locale/option
        // resolution in `intl::resolve_locale_compare`) lives outside the
        // `intl-namespace` gate. Triggering on it linked ~390 KB of unused
        // `Intl.*` constructors into every program that sorts with it.
        if hir_debug.contains("\"Intl\"")
            || hir_debug.contains("property: \"NumberFormat\"")
            || hir_debug.contains("property: \"DateTimeFormat\"")
            || hir_debug.contains("property: \"Collator\"")
            || hir_debug.contains("property: \"RelativeTimeFormat\"")
            || hir_debug.contains("property: \"ListFormat\"")
            || hir_debug.contains("property: \"PluralRules\"")
            || hir_debug.contains("property: \"DisplayNames\"")
            || hir_debug.contains("property: \"DurationFormat\"")
            || hir_debug.contains("property: \"Segmenter\"")
            || hir_debug.contains("property: \"getCanonicalLocales\"")
            || hir_debug.contains("property: \"supportedValuesOf\"")
            || hir_debug.contains("property: \"supportedLocalesOf\"")
            || hir_debug.contains("toLocale")
        {
            found.uses_intl_namespace = true;
        }
        // Per-namespace `globalThis` member tables (`Math`/`JSON`/`Reflect`/
        // `Atomics`). Static call sites (`Math.max(x)`, `JSON.stringify(v)`)
        // lower to codegen intrinsics that never touch these tables, so a
        // surviving mention of the name means the namespace may be used as a
        // VALUE (`const m = Math`, `Object.keys(JSON)`) — exactly when the
        // members must exist. Math value reads lose that name entirely, so
        // also scan its supported member names. (`hir_debug` includes class
        // bodies, so an extracted method in a constructor, method, accessor,
        // or field initializer cannot be pruned.) Bare matching stays
        // over-approximate on purpose (a false positive only costs size).
        if module_uses_global_math(hir_module) {
            found.uses_global_math = true;
        }
        // Direct serialization needs its cache roots, but cannot create a
        // parsed value or lazy tape. Namespace values still select the engine.
        found.uses_json_format |=
            hir_debug.contains("JsonStringify") || hir_debug.contains("JsonIsRawJson");
        if hir_debug.contains("JsonParse")
            || hir_debug.contains("requireJsonDisk")
            || hir_debug.contains("JsonRawJson")
            || hir_debug.contains("property: \"json\"")
            || hir_debug.contains("method: \"json\"")
        {
            found.uses_json_engine = true;
        }
        if hir_debug.contains("\"JSON\"")
            || ["parse", "stringify", "rawJSON", "isRawJSON"]
                .iter()
                .any(|name| {
                    hir_debug.contains(&format!("object: GlobalGet(0), property: \"{name}\""))
                })
        {
            found.uses_global_json = true;
        }
        if hir_debug.contains("\"Reflect\"") {
            found.uses_global_reflect = true;
        }
        if hir_debug.contains("\"Atomics\"") {
            found.uses_global_atomics = true;
        }
        // Web-platform member tables. Identifier tokens cover explicit use
        // (`new URL(u)`, `new TextDecoder()`, `crypto.subtle`); the fetch
        // value types additionally ride `uses_fetch`, because a `fetch()`
        // result is a `Response` whose methods the source may reach without
        // ever naming the type. Over-approximate by construction.
        if hir_debug.contains("\"URL")
            // …and the nodes the URL lowering folds a construction into, which
            // carry no quoted type name: the same matcher gap #340/#341 found
            // in the text arm below, and the shape the fetch fallback above
            // already guards against ("the rule is zero false negatives").
            // Latent today, because a URL instance's methods are OWN FIELDS
            // (#10823) rather than prototype members — and load-bearing the
            // moment that family moves onto `URL.prototype`, since
            // `populate_builtin_prototype_methods` builds it only under this
            // feature. Over-matching costs size, never correctness.
            || hir_debug.contains("UrlNew")
            || hir_debug.contains("UrlParse")
            || hir_debug.contains("UrlCanParse")
            || hir_debug.contains("UrlPatternNew")
            || hir_debug.contains("UrlSearchParams")
            // `node:url` factories hand back WHATWG URL instances too
            // (`pathToFileURL(p).href`), and since a9c6b0202 their components
            // are `URL.prototype` accessors that are populated only under this
            // feature: without it `.href` reads `undefined` (#11560). Same
            // tokens as the url-engine gate's node:url arm.
            || hir_debug.contains("module: \"url\"")
            || hir_debug.contains("String(\"node:url\")")
            || hir_debug.contains("String(\"url\")")
            || hir_debug.contains("pathToFileURL")
        {
            found.uses_global_url = true;
        }
        // Both spellings, and the second one is load-bearing (#340/#341):
        // a quoted type name (`(globalThis as any).TextDecoder`, `"TextDecoder"`)
        // AND the HIR nodes the text lowering folds a construction into
        // (`TextEncoderNew`, `TextDecoderNew`, `TextDecoderDecode`, …), which
        // carry no quotes at all. A text instance is an ordinary object
        // linked to `TextEncoder.prototype` / `TextDecoder.prototype`, and those
        // prototypes — carrying the family's methods and accessors — are built
        // by `populate_builtin_prototype_methods` only under this feature. Without
        // the unquoted match, a program that constructs a decoder without ever naming
        // the type in quotes would get an instance with no prototype, and every
        // `d.decode` / `d.encoding` read on it would answer `undefined`.
        // `crates/perry/tests/text_decoder_dynamic_surface.rs` is exactly that
        // program shape.
        if hir_debug.contains("\"Text")
            || hir_debug.contains("TextEncoder")
            || hir_debug.contains("TextDecoder")
        {
            found.uses_global_text = true;
        }
        if hir_debug.contains("\"WebSocket\"") {
            found.uses_global_websocket = true;
        }
        if hir_debug.contains("rypto") || hir_debug.contains("\"subtle\"") {
            found.uses_global_webcrypto = true;
        }
        found.names_global_webfetch_member = FETCH_GLOBALS
            .iter()
            .any(|name| hir_debug.contains(&format!("\"{name}\"")));
        // A native-browser program reads these globals from the host realm
        // (`globals_are_perrys` above): Perry installs no global fetch surface
        // there, so a `new Blob()` or `x instanceof File` selects nothing.
        if globals_are_perrys
            && (found.uses_fetch || (found.names_global_webfetch_member && global_object_as_this))
        {
            found.uses_global_webfetch = true;
            // Installing the global surface also installs what the runtime
            // calls through it: the constructors register from perry-stdlib
            // web-fetch (install_fetch), so the stdlib must be linked.
            found.needs_stdlib = true;
        }
        // `process` IPC channel properties. Bare-token matching on purpose:
        // the property name reaches the runtime as a string, so any `send` /
        // `disconnect` / `connected` / `channel` mention enables the path. A
        // miss would make `process.send` undefined at runtime, so this errs
        // heavily toward enabling.
        if hir_debug.contains("\"send\"")
            || hir_debug.contains("\"disconnect\"")
            || hir_debug.contains("\"connected\"")
            || hir_debug.contains("\"channel\"")
        {
            found.uses_proc_ipc = true;
        }
        // A discarded, statically isolated signal/exit arrow registration
        // cannot expose an IPC channel. Unknown callbacks/events and escaping
        // listener results still select the full process namespace (#13659).
        if process_ipc::needed(hir_module) {
            found.uses_proc_ipc = true;
        }
        // `uncaughtException`, its monitor event, the names of both capture
        // setters, and a registration that names no event literally. One made
        // through an alias of `process` with a computed name is not seen: a
        // throw of the top level then ends the program without asking it.
        if hir_debug.contains("ncaughtException")
            || module_registers_computed_process_event(hir_module)
        {
            found.may_take_uncaught = true;
            found.uses_os = true;
        }
        // `Intl.Locale`, `Intl.getCanonicalLocales(...)`, and
        // `Intl.*.supportedLocalesOf(...)` gate `perry-runtime/intl-locale`
        // (ICU4X BCP-47 canonicalization + likely-subtag expansion). These lower
        // with the constructor/method name as a `property` token.
        if hir_debug.contains("property: \"getCanonicalLocales\"")
            || hir_debug.contains("property: \"supportedLocalesOf\"")
            || hir_debug.contains("property: \"Locale\"")
        {
            found.uses_intl_locale = true;
        }
        // `Intl.DateTimeFormat` / `Date.prototype.toLocale{,Date,Time}String`
        // gate `perry-runtime/intl-datetime` (icu4x `icu_datetime` + CLDR
        // date-time patterns). `toLocaleString` is ambiguous (Number also has
        // one) but including the feature for a number-only program only costs a
        // little size, whereas MISSING it on a date-formatting program drops
        // byte-parity — so we err toward enabling.
        if hir_debug.contains("property: \"DateTimeFormat\"")
            || hir_debug.contains("property: \"toLocaleString\"")
            || hir_debug.contains("property: \"toLocaleDateString\"")
            || hir_debug.contains("property: \"toLocaleTimeString\"")
            || hir_debug.contains("method: \"toLocaleString\"")
            || hir_debug.contains("method: \"toLocaleDateString\"")
            || hir_debug.contains("method: \"toLocaleTimeString\"")
        {
            found.uses_intl_datetime = true;
        }
    }

    // Detect heap-snapshot / `process.report` usage, the only user-facing APIs
    // behind the `diagnostics` feature (~95 KB of cold-path JSON serializers +
    // the `serde_json` pulled only by them). `v8.getHeapSnapshot` /
    // `v8.writeHeapSnapshot` lower to `NativeMethodCall { method: "…" }`;
    // `process.report` is a member read of `process` (`module_names_process_report`),
    // or a `report` member read anywhere in a module that holds `process` as a
    // value. A binding merely named `report` is not a use. The env-driven dev
    // diagnostics (GC-diag / typed-feedback JSON) ride the same feature and
    // degrade gracefully when off, so they need no detection.
    {
        if hir_debug.contains("method: \"getHeapSnapshot\"")
            || hir_debug.contains("method: \"writeHeapSnapshot\"")
            || hir_debug.contains("method: \"generateHeapSnapshot\"")
            || module_names_process_report(hir_module)
            || (module_reads_process_by_value(hir_module)
                && hir_debug.contains(r#"property: "report""#))
        {
            found.uses_diagnostics = true;
        }
        // Default/require bindings need the same UDP hooks as direct calls.
        // A createRequire import can resolve dgram without a static reference.
        let imports_dgram_or_create_require = hir_module.imports.iter().any(|import| {
            if import.type_only || import.runtime_erased {
                return false;
            }
            let bare = import
                .source
                .strip_prefix("node:")
                .unwrap_or(&import.source);
            bare == "dgram"
                || (bare == "module"
                    && import.specifiers.iter().any(|specifier| {
                        matches!(
                            specifier,
                            perry_hir::ImportSpecifier::Named { imported, .. }
                                if imported == "createRequire"
                        )
                    }))
        });
        if imports_dgram_or_create_require
            || hir_debug.contains("module: \"dgram\"")
            || hir_debug.contains("NativeModuleRef(\"dgram\")")
        {
            found.uses_dgram = true;
        }
        // Cluster forks child processes whose stdio pipes need net sockets.
        let imports_child_process_or_create_require = hir_module.imports.iter().any(|import| {
            if import.type_only || import.runtime_erased {
                return false;
            }
            let bare = import
                .source
                .strip_prefix("node:")
                .unwrap_or(&import.source);
            matches!(bare, "child_process" | "cluster")
                || (bare == "module"
                    && import.specifiers.iter().any(|specifier| {
                        matches!(
                            specifier,
                            perry_hir::ImportSpecifier::Named { imported, .. }
                                if imported == "createRequire"
                        )
                    }))
        });
        if imports_child_process_or_create_require
            || hir_debug.contains("module: \"child_process\"")
            || hir_debug.contains("NativeModuleRef(\"child_process\")")
            || hir_debug.contains("module: \"cluster\"")
            || hir_debug.contains("NativeModuleRef(\"cluster\")")
        {
            found.uses_child_process = true;
        }
        // `node:test` → gates `perry-runtime/mod-node-test` (the runner, and
        // with it the JSON serializer its snapshot assertions call). Like
        // dgram it is runtime-only, so `requires_stdlib` is false for it and
        // `native_module_imports` never learns about it. Match the import
        // list rather than the lowered body: `node:test` reaches the body as
        // `module: "test"`, but `node:test/reporters` lowers its specifiers
        // to bare `ExternFuncRef`s and leaves no module marker there at all,
        // so a body-only scan links a program that calls
        // `js_node_submod_install_test_reporters` against a runtime that no
        // longer defines it.
        {
            found.uses_node_test = hir_module.imports.iter().any(|import| {
                let bare = import
                    .source
                    .strip_prefix("node:")
                    .unwrap_or(&import.source);
                bare == "test" || bare == "test/reporters"
            });
        }
        if debug_hir_uses_get_builtin_module(&hir_debug) {
            found.uses_get_builtin_module = true;
        }
        if hir_debug.contains("\"upgradeToTLS\"") {
            found.uses_upgrade_to_tls = true;
        }
    }

    // Detect readline usage via process.stdin raw/lifecycle methods. These
    // don't go through an `import 'readline'` statement, so the import-based
    // needs_stdlib detection above misses them.
    {
        if hir_debug.contains("ProcessStdinSetRawMode")
            || hir_debug.contains("ProcessStdinOn")
            || hir_debug.contains("ProcessStdinRemoveListener")
            || hir_debug.contains("ProcessStdinLifecycle")
        {
            found.needs_stdlib = true;
            found.native_module_imports.insert("readline".to_string());
        }
    }
    found
}

#[cfg(test)]
mod tests;

/// Whether `debug` names `name` other than in the arm a direct `name.member()`
/// takes when the program has replaced a member of `name`. That arm needs a
/// write to `name`, and the write names it outside the guard.
fn names_outside_patched_guard(debug: &str, name: &str) -> bool {
    let guard = format!("NamespacePatched(\"{name}\"), then_expr: ");
    let quoted = format!("\"{name}\"");
    let mut rest = debug;
    while let Some(at) = rest.find(&guard) {
        if rest[..at].contains(&quoted) {
            return true;
        }
        rest = &rest[at + guard.len()..];
        rest = &rest[debug_value_len(rest)..];
    }
    rest.contains(&quoted)
}

/// The length of the `Debug` value `text` starts with, up to the `,` or the
/// closing bracket that ends it.
fn debug_value_len(text: &str) -> usize {
    let (mut depth, mut in_string, mut escaped) = (0usize, false, false);
    for (at, byte) in text.bytes().enumerate() {
        if in_string {
            match byte {
                _ if escaped => escaped = false,
                b'\\' => escaped = true,
                b'"' => in_string = false,
                _ => {}
            }
            continue;
        }
        match byte {
            b'"' => in_string = true,
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' | b',' if depth == 0 => return at,
            b')' | b']' | b'}' => depth -= 1,
            _ => {}
        }
    }
    text.len()
}
