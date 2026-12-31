//! The optional runtime/stdlib features a program installs from the prebuilt
//! archives, and the compile-time instrument requests.

use perry_runtime_manifest::NodeApiReach;
use std::collections::BTreeSet;

use super::super::CompilationContext;
use super::super::dynamic_code::DynamicGroup;

/// Whether a run-time string can reach `group`: an interpreted body,
/// `process.getBuiltinModule`, or a `globalThis` value used by a run-time key.
/// A group the host listed in `perry.dynamicCode.exclude` drops all three;
/// static uses are the callers' own `ctx.uses_*` terms, which this never
/// replaces.
fn reaches_at_run_time(ctx: &CompilationContext, group: DynamicGroup) -> bool {
    !ctx.dynamic_code_exclude.contains(&group)
        && ((ctx.uses_get_builtin_module && group.reached_by_builtin_modules())
            || super::installs_dyn_eval(ctx)
            || (ctx.global_object_escapes && group.reached_by_global_escape())
            || ctx.reached_by_run_time_key.contains(&group))
}

/// A process IPC channel can exist: a static use, or a `globalThis` value used
/// with a run-time key (`globalThis[name]`) unless the host excluded `ipc`.
/// Gates the producers an IPC message can need (RegExp, BigInt, thread codec).
fn ipc_channel_possible(ctx: &CompilationContext) -> bool {
    ctx.uses_proc_ipc
        || (ctx.global_object_escapes && !ctx.dynamic_code_exclude.contains(&DynamicGroup::Ipc))
}

/// The perf_hooks family (the `performance` object, marks, measures,
/// observers, histograms, timerify) is installed. When it is not, the only
/// `performance` use in the program is `performance.now()`, which codegen
/// lowers to the clock (`CompileOptions::performance_now_is_clock`).
pub(crate) fn links_perf_hooks(ctx: &CompilationContext) -> bool {
    ctx.uses_perf_hooks
        || super::resolves_builtins_at_run_time(ctx)
        || ctx.native_addons_reach(NodeApiReach::World)
        || ctx.native_module_imports.contains("perf_hooks")
}

/// K-B1 R-STDIO-VALUE-REACH: the stdio stream objects (`process.stdout`,
/// `process.stderr`, `process.stdin`) are linked, through the
/// `process-stdio` install, only when the program can hold one as a value:
/// a module's shape says so (`perry_hir::stdio_reach`), the program
/// resolves builtins at run time (dynamic code, `getBuiltinModule`), the
/// global object escapes, a native addon reaches the world, or hands out its
/// receiver (the global object of a plain call) to a read of `process` or
/// `console`, or it imports a module that hands out stdio streams. Otherwise the streams are never
/// born, and `process.stdout.write(...)` is the builtin write on fd 1
/// (`CompileOptions::process_stdio_unlinked`).
pub(crate) fn links_process_stdio(ctx: &CompilationContext) -> bool {
    ctx.reaches_process_stdio
        || super::resolves_builtins_at_run_time(ctx)
        || ctx.global_object_escapes
        || ctx.native_addons_reach(NodeApiReach::World)
        || (ctx.reads_console_or_process_member && !ctx.native_addons.is_empty())
        || ctx.native_module_imports.iter().any(|m| {
            matches!(
                m.strip_prefix("node:").unwrap_or(m),
                "tty"
                    | "readline"
                    | "readline/promises"
                    | "repl"
                    | "child_process"
                    | "node-pty"
                    | "@lydell/node-pty"
                    | "bun-pty"
            )
        })
}

fn needs_http2_constants(ctx: &CompilationContext) -> bool {
    ctx.native_module_imports.contains("http2") || reaches_at_run_time(ctx, DynamicGroup::Http2)
}

/// `node:test` drags in the whole runner, and with it the JSON serializer its
/// snapshot assertions call. Keep it for a program that imports either entry
/// point, or that can reach any builtin by a run-time string.
fn needs_node_test(ctx: &CompilationContext) -> bool {
    ctx.uses_node_test || reaches_at_run_time(ctx, DynamicGroup::NodeTest)
}

/// Cache key for the auto-optimize target dir + build stamp. Hashed into the
/// `target/perry-auto-<hash>` dir name so each (features, panic-mode, target,
/// runtime-gate, co-built wrapper set, version) combination gets its own
/// incremental cache. Kept in one place so `build_optimized_libs` and its
/// freshness tests can never drift.
/// Run-time knobs served only by perry-runtime's `gc-instruments` feature.
/// Must match `INSTRUMENT_KNOBS` in `perry-runtime/src/gc/instruments.rs`
/// (pinned by `gc_instrument_knobs_match_the_runtime`).
pub(crate) const GC_INSTRUMENT_KNOBS: &[&str] = &[
    "PERRY_GC_CENSUS",
    "PERRY_GC_PROTECT_FROMSPACE",
    "PERRY_GC_PROTECT_OLD_SWEEP",
    "PERRY_GC_BUDGETED_OLD_RECLAIM",
    "PERRY_GC_SCHEDULE_SEED",
    "PERRY_GC_FROMSPACE_SCAN",
    "PERRY_GC_FROMSPACE_SCAN_ABORT",
    "PERRY_ALLOC_SITE_SAMPLE",
    "PERRY_GC_VERIFY_MARK",
    "PERRY_STACK_SYMBOLS",
    "PERRY_FIELD_REPR_VERIFY",
    "PERRY_GROWING_STRINGS",
];

fn all_instruments_requested() -> bool {
    std::env::var("PERRY_GC_INSTRUMENTS")
        .is_ok_and(|v| matches!(v.trim(), "1" | "true" | "on" | "yes"))
}

/// Link the GC instruments into this build: `PERRY_GC_INSTRUMENTS=1`, or any
/// instrument knob set while compiling (so `PERRY_GC_SCHEDULE_SEED=7 perry
/// compile … && PERRY_GC_SCHEDULE_SEED=7 ./a.out` just works).
pub(crate) fn gc_instruments_requested() -> bool {
    all_instruments_requested()
        || GC_INSTRUMENT_KNOBS
            .iter()
            .any(|knob| std::env::var_os(knob).is_some_and(|v| !v.is_empty()))
}

/// Run-time knobs served only by perry-runtime's `hot-diag` feature (#10572).
/// Must match `HOT_DIAG_KNOBS` in `perry-runtime/src/hot_diag.rs` (pinned by
/// `hot_diag_knobs_match_the_runtime`).
pub(crate) const HOT_DIAG_KNOBS: &[&str] = &[
    "PERRY_REGEX_DIAG",
    "PERRY_ENUM_DIAG",
    "PERRY_RECEIVER_REPR_DIAG",
];

/// Link the hot-path diagnostics into this build: `PERRY_GC_INSTRUMENTS=1`
/// (every runtime instrument), or a hot-diag knob armed while compiling. A
/// knob counts as armed under the runtime's own spelling rules
/// (`hot_diag::sink_from_env`): `0`/`off`/`false`/`no` leave it off.
pub(crate) fn hot_diag_requested() -> bool {
    all_instruments_requested()
        || HOT_DIAG_KNOBS.iter().any(|knob| {
            std::env::var(knob)
                .is_ok_and(|v| !matches!(v.trim(), "" | "0" | "off" | "false" | "no"))
        })
}

/// Run-time knobs served only by the GC diagnostics that
/// `js_runtime_install_diagnostics` installs (perry-runtime
/// `gc::diagnostic_hooks::install`): the per-collection `[gc-log]` line, the
/// `PERRY_GC_DIAG` reports, and the evacuation verifier, which runs only in the
/// diagnostic collector specialization.
pub(crate) const GC_DIAGNOSTIC_KNOBS: &[&str] = &[
    "PERRY_GC_DIAG",
    "PERRY_GC_LOG",
    "PERRY_GC_VERIFY_EVACUATION",
];

/// Install the GC diagnostics in this build: one of [`GC_DIAGNOSTIC_KNOBS`]
/// on while compiling (by the runtime's value rules: `1`/`true`/`on`/`yes`),
/// or `PERRY_GC_TRACE`, whose JSON is built by the same install. A program
/// whose installs are selected from its own features (auto-optimized native
/// links, every WASI link) otherwise installs them only for a diagnostics API,
/// so `PERRY_GC_LOG=1 perry compile … && PERRY_GC_LOG=1 ./a.out` logs, as the
/// instrument knobs do.
pub(crate) fn gc_diagnostics_requested() -> bool {
    gc_trace_requested()
        || GC_DIAGNOSTIC_KNOBS.iter().any(|knob| {
            std::env::var(knob).is_ok_and(|v| {
                matches!(
                    v.trim().to_ascii_lowercase().as_str(),
                    "1" | "true" | "on" | "yes"
                )
            })
        })
}

/// Install the diagnostic collector body from the first collection on
/// (perry-runtime `js_runtime_install_gc_diagnostics`): a knob whose output
/// that body produces (`PERRY_GC_DIAG`, `PERRY_GC_VERIFY_EVACUATION`,
/// `PERRY_GC_TRACE`) on while compiling. `PERRY_GC_LOG`'s line is an observer
/// and needs only the diagnostics install, so a build compiled for it
/// collects with the same body as one without. Without such a knob the body
/// waits for the program's first heap snapshot or `process.report`.
pub(crate) fn gc_collector_diagnostics_requested() -> bool {
    gc_trace_requested()
        || ["PERRY_GC_DIAG", "PERRY_GC_VERIFY_EVACUATION"]
            .iter()
            .any(|knob| {
                std::env::var(knob).is_ok_and(|v| {
                    matches!(
                        v.trim().to_ascii_lowercase().as_str(),
                        "1" | "true" | "on" | "yes"
                    )
                })
            })
}

/// Whether this compile asks for `PERRY_GC_TRACE` output (the telemetry and
/// typed-feedback JSON, which only the instrumented archives carry).
/// Shared with the build-level no-op cache so the cache uses the same decision
/// as runtime selection.
pub(crate) fn gc_trace_requested() -> bool {
    std::env::var("PERRY_GC_TRACE")
        .ok()
        .is_some_and(|value| value == "1" || value.eq_ignore_ascii_case("true"))
}

/// Whether this compile links the instrumented prebuilt archives
/// (`libperry_runtime_instr.a` and its stdlib / wrapper siblings, built by
/// `scripts/build/instr_runtime.sh`) instead of the default ones. The default
/// archives carry no GC/diagnostic instruments, so the choice is made here,
/// before codegen, from the same knobs the instruments answer to: any
/// instrument or hot-diag knob set while compiling, `PERRY_GC_INSTRUMENTS=1`,
/// `PERRY_GC_TRACE=1`, or a contract build (`PERRY_CHECK_CONTRACTS=1`, whose
/// witnesses and checks the instrumented variant also carries). A
/// `PERRY_VERIFY_FACTS=1` compile alone links the default archives; its
/// lifetime claims are emitted only when one of these knobs also selects the
/// variant (`perry_codegen::verify_facts::life_claims_on`).
/// `PERRY_LIFE_MEASURE` (LIFE I1): compile time only, like
/// `PERRY_GC_INSTRUMENTS`; its hooks exist only in the instrumented variant,
/// so a measure build against the default archives fails to link. Not a
/// run-time instrument knob: the default runtime reads nothing new.
fn life_measure_requested() -> bool {
    perry_codegen::verify_facts::life_measure_requested()
}

pub(crate) fn instrumented_variant_requested() -> bool {
    gc_instruments_requested()
        || life_measure_requested()
        || hot_diag_requested()
        || gc_trace_requested()
        || crate::commands::compile::program_facts::contracts_requested()
}

/// The archive file name the current compile links for `name` (a default
/// archive name such as `libperry_runtime.a` or `perry_stdlib.lib`): the
/// instrumented variant inserts `_instr` before the extension.
pub(crate) fn variant_archive_name(name: &str) -> String {
    variant_archive_name_for(name, instrumented_variant_requested())
}

/// [`variant_archive_name`] for an explicit choice of variant.
pub(crate) fn variant_archive_name_for(name: &str, instrumented: bool) -> String {
    if !instrumented {
        return name.to_string();
    }
    match name
        .strip_suffix(".a")
        .map(|stem| (stem, ".a"))
        .or_else(|| name.strip_suffix(".lib").map(|stem| (stem, ".lib")))
    {
        Some((stem, ext)) => format!("{stem}_instr{ext}"),
        None => name.to_string(),
    }
}

/// Node built-in modules whose native implementation never hands a pattern
/// to the RegExp compiler (#16109): no glob matching, no (de)serialization
/// of a RegExp, no evaluation of source text. A RegExp a program passes to
/// one of them (`assert.match`) was compiled where the program built it,
/// which `feature_detect/regex_unicode.rs` sees. Any module not listed here,
/// npm shims included, stays an open producer.
fn module_never_compiles_patterns(module: &str) -> bool {
    matches!(
        module.strip_prefix("node:").unwrap_or(module),
        "assert"
            | "assert/strict"
            | "async_hooks"
            | "buffer"
            | "console"
            | "constants"
            | "crypto"
            | "dgram"
            | "diagnostics_channel"
            | "dns"
            | "dns/promises"
            | "events"
            | "http"
            | "http2"
            | "https"
            | "net"
            | "os"
            | "perf_hooks"
            | "process"
            | "punycode"
            | "querystring"
            | "readline"
            | "readline/promises"
            | "stream"
            | "stream/consumers"
            | "stream/promises"
            | "stream/web"
            | "string_decoder"
            | "timers"
            | "timers/promises"
            | "tls"
            | "tty"
            | "util"
            | "util/types"
            | "zlib"
    )
}

/// Whether the program can receive a value whose kind its source never names.
/// Runtime groups chosen by the names a source mentions are sound only when
/// this is false.
fn values_from_outside(ctx: &CompilationContext) -> bool {
    ctx.has_opaque_imports
        || !ctx.native_module_imports.is_empty()
        || !ctx.js_modules.is_empty()
        || !ctx.native_libraries.is_empty()
        || !ctx.native_addons.is_empty()
        || (ctx.needs_ui && !ctx.web_dom_is_closed)
        || ctx.needs_plugins
        || ctx.needs_wasm_runtime
        || ctx.uses_worker_threads
        || ctx.uses_thread_codec
        || ctx.uses_dynamic_import_options
        || ctx.has_build_time_execution
        || ctx.bun_platform
        || ctx.uses_fetch
        || ctx.uses_global_webfetch
        || ctx.uses_global_webcrypto
        || ctx.uses_global_websocket
        || ctx.global_object_escapes
        || ipc_channel_possible(ctx)
        || super::resolves_builtins_at_run_time(ctx)
}

pub(crate) fn auto_optimized_cross_features(
    ctx: &CompilationContext,
    features: &BTreeSet<&'static str>,
    cli_features: &[String],
) -> Vec<String> {
    let mut cross_features: Vec<String> = vec![
        // perry-runtime's "full" feature gates plugin + os.hostname/homedir.
        // Auto-mode keeps it on so existing behavior is preserved; the
        // panic mode is what shrinks the binary.
        "perry-runtime/full".to_string(),
    ];
    for f in features {
        cross_features.push(format!("perry-stdlib/{}", f));
    }
    // CLI `--features` values that target the runtime (game-loop entry-point
    // shims gated behind `ios-game-loop` / `watchos-game-loop` in
    // `perry-runtime/Cargo.toml`) need `perry-runtime/<f>` passed through, not
    // `perry-stdlib/<f>` — they gate a Rust module, not an npm dep surface.
    for f in cli_features {
        if f == "ios-game-loop" || f == "watchos-game-loop" || f == "ohos-napi" {
            cross_features.push(format!("perry-runtime/{}", f));
        }
    }
    // Issue #76 — install the WebAssembly engine (`js_runtime_install_wasm_host`)
    // when the program references `WebAssembly.*`, and the Node-API host
    // (#8523) for an approved native addon. Both are always compiled into the
    // runtime archive and reached only through their installs.
    if ctx.needs_wasm_runtime {
        cross_features.push("perry-runtime/wasm-host".to_string());
    }
    if !ctx.native_addons.is_empty() {
        cross_features.push("perry-runtime/node-api-host".to_string());
    }
    if ctx.bun_platform
        || ctx.native_module_imports.contains("bun")
        || ctx.uses_dynamic_import_options
    {
        cross_features.push("perry-runtime/bun-cli-utils".to_string());
    }
    // Binary-size feature gating (kept in sync with the inline list on `main`):
    // each engine/table is linked only when the program actually uses it.
    // V8/IPC/worker deserialization can materialize a RegExp supplied by
    // another program, even when this program has no RegExp literal.
    if ctx.uses_regex
        || ipc_channel_possible(ctx)
        || super::resolves_builtins_at_run_time(ctx)
        || ctx.native_module_imports.contains("v8")
        || ctx.native_module_imports.contains("worker_threads")
    {
        cross_features.push("perry-runtime/regex-engine".to_string());
    }
    let needs_dyn_eval = super::installs_dyn_eval(ctx);
    // Native producers can compile patterns or deserialize programs without a
    // RegExp HIR node. Their inputs are open unless the whole source is owned.
    if ctx.uses_regex_unicode
        || ipc_channel_possible(ctx)
        || super::resolves_builtins_at_run_time(ctx)
        || ctx.uses_worker_threads
        || (ctx.needs_ui && !ctx.web_dom_is_closed)
        || ctx.needs_plugins
        // Also a closed one: it can replace `flags` of a RegExp it is handed.
        || !ctx.native_addons.is_empty()
        || ctx
            .native_module_imports
            .iter()
            .any(|module| !module_never_compiles_patterns(module))
    {
        cross_features.push("perry-runtime/regex-unicode".to_string());
    }
    // A native addon reaches what its Node-API imports reach: an open one
    // every global subsystem, a closed one the subsystems of the values it
    // creates (`node_api_host_symbols.txt`). The Node-API host itself is
    // installed for any addon (above).
    let addon_world = ctx.native_addons_reach(NodeApiReach::World);
    if ctx.uses_temporal || reaches_at_run_time(ctx, DynamicGroup::Temporal) || addon_world {
        cross_features.push("perry-runtime/temporal".to_string());
    }
    if ctx.uses_url
        || reaches_at_run_time(ctx, DynamicGroup::Url)
        || ctx
            .native_module_imports
            .iter()
            .any(|module| matches!(module.as_str(), "url" | "module"))
        || addon_world
    {
        cross_features.push("perry-runtime/url-engine".to_string());
    }
    if ctx.uses_string_normalize {
        cross_features.push("perry-runtime/string-normalize".to_string());
    }
    // As for `Intl.DisplayNames` below, dynamic code does not select the tables.
    if ctx.uses_collation {
        cross_features.push("perry-runtime/intl-collation".to_string());
    }
    if ctx.uses_intl_segmenter {
        cross_features.push("perry-runtime/intl-segmenter".to_string());
    }
    // `Intl.*` namespace surface — see perry-runtime's `intl-namespace`. A
    // deferred dynamic-code site can construct `Intl.…` from a runtime string,
    // so force it on there too (mirrors the dyn-eval regex rule).
    if ctx.uses_intl_namespace || reaches_at_run_time(ctx, DynamicGroup::Intl) {
        cross_features.push("perry-runtime/intl-namespace".to_string());
    }
    // The `Intl.DisplayNames` name tables (`intl-display-names`, about 7 MB)
    // follow the source text alone. Dynamic code does not select them: the
    // constructor and its validation belong to `intl-namespace`, and without
    // the tables `of` returns its `fallback`.
    if ctx.uses_intl_display_names {
        cross_features.push("perry-runtime/intl-display-names".to_string());
    }
    let io_module = ctx.native_module_imports.iter().any(|module| {
        matches!(
            module.as_str(),
            "net"
                | "tls"
                | "http"
                | "https"
                | "http2"
                | "dgram"
                | "dns"
                | "dns/promises"
                | "fs"
                | "fs/promises"
                | "child_process"
                | "worker_threads"
                | "readline"
                | "readline/promises"
                | "node-pty"
                | "zlib"
                | "crypto"
        )
    });
    // Native producers include binary deserialization, bigint-valued OS/fs
    // metadata, FFI, histogram and WebAssembly results. Their returned values
    // must keep the generic BigInt operators and formatting paths installed.
    if features.contains("crypto")
        || features.contains("database-sqlite")
        || ctx.uses_bigint
        // `bytes[k](0)` and `view[k](0)` can read a 64-bit integer.
        || (ctx.uses_typedarray && ctx.uses_computed_member_keys)
        || ipc_channel_possible(ctx)
        || super::resolves_builtins_at_run_time(ctx)
        || ctx.uses_temporal
        || ctx
            .reached_by_run_time_key
            .contains(&DynamicGroup::Temporal)
        || ctx.global_object_escapes
        || ctx.needs_wasm_runtime
        || ctx.native_addons_reach(NodeApiReach::Bigint)
        || ctx.native_module_imports.iter().any(|m| {
            matches!(
                m.as_str(),
                "v8" | "worker_threads"
                    | "child_process"
                    | "fs"
                    | "fs/promises"
                    | "os"
                    | "perf_hooks"
                    | "bun"
                    | "bun:ffi"
                    | "crypto"
                    | "sqlite"
                    | "bun:sqlite"
            )
        })
    {
        cross_features.push("perry-runtime/bigint".to_string());
    }
    if ctx.uses_date
        || super::resolves_builtins_at_run_time(ctx)
        || ipc_channel_possible(ctx)
        || ctx.native_addons_reach(NodeApiReach::Date)
        || ctx.native_module_imports.iter().any(|m| {
            matches!(
                m.as_str(),
                "v8" | "worker_threads"
                    | "child_process"
                    | "fs"
                    | "fs/promises"
                    | "crypto"
                    | "bun"
                    | "bun:ffi"
            )
        })
    {
        cross_features.push("perry-runtime/date".to_string());
    }
    if links_perf_hooks(ctx) {
        cross_features.push("perry-runtime/perf-hooks".to_string());
    }
    if ctx.uses_os
        || links_process_stdio(ctx)
        || super::resolves_builtins_at_run_time(ctx)
        || ipc_channel_possible(ctx)
        || addon_world
        || ctx.native_module_imports.iter().any(|m| {
            matches!(
                m.as_str(),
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
    {
        cross_features.push("perry-runtime/os".to_string());
    }
    if links_process_stdio(ctx) {
        cross_features.push("perry-runtime/process-stdio".to_string());
    }
    if ctx.uses_messaging
        || super::resolves_builtins_at_run_time(ctx)
        || addon_world
        || ctx.native_module_imports.contains("worker_threads")
    {
        cross_features.push("perry-runtime/messaging".to_string());
    }
    if ctx.uses_event_target
        || super::resolves_builtins_at_run_time(ctx)
        || ctx.uses_thread_codec
        || ctx.uses_perf_hooks
        || ctx.uses_messaging
        || ctx.uses_fetch
        || ctx.uses_global_webfetch
        || ctx.uses_global_webcrypto
        || ctx.uses_global_websocket
        || addon_world
        || ctx.native_module_imports.iter().any(|m| {
            matches!(
                m.as_str(),
                // `req.signal` of the http modules is an AbortSignal.
                "http"
                    | "https"
                    | "http2"
                    | "perf_hooks"
                    | "crypto"
                    | "worker_threads"
                    | "undici"
                    | "bun"
                    | "perry/thread"
            )
        })
    {
        cross_features.push("perry-runtime/event-target".to_string());
    }
    if ctx.uses_navigator || super::resolves_builtins_at_run_time(ctx) || addon_world {
        cross_features.push("perry-runtime/navigator".to_string());
    }
    if ctx.uses_typedarray
        || ipc_channel_possible(ctx)
        || super::resolves_builtins_at_run_time(ctx)
        || ctx.uses_thread_codec
        || ctx.uses_fetch
        || ctx.uses_global_webfetch
        || ctx.uses_global_webcrypto
        || ctx.uses_global_websocket
        || ctx.native_addons_reach(NodeApiReach::Typedarray)
        || ctx.native_module_imports.iter().any(|m| {
            matches!(
                m.as_str(),
                "buffer"
                    | "fs"
                    | "fs/promises"
                    | "crypto"
                    | "v8"
                    | "http"
                    | "http2"
                    | "https"
                    | "net"
                    | "tls"
                    | "dgram"
                    | "worker_threads"
                    | "child_process"
                    | "process"
                    | "os"
                    | "bun"
                    | "bun:jsc"
                    | "bun:ffi"
                    | "sqlite"
                    | "perry/thread"
            )
        })
    {
        cross_features.push("perry-runtime/typedarray".to_string());
    }
    if ctx.uses_typedarray || values_from_outside(ctx) {
        cross_features.push("perry-runtime/byte-dispatch".to_string());
    }
    // `Atomics.waitAsync` returns a promise.
    if ctx.uses_promises
        || ctx.uses_global_atomics
        // `Array[k]` can name `fromAsync`.
        || ctx.uses_computed_member_keys
        || values_from_outside(ctx)
    {
        cross_features.push("perry-runtime/promise-api".to_string());
    }
    // `array[k]` can name `values`.
    if ctx.uses_iterators || ctx.uses_computed_member_keys || values_from_outside(ctx) {
        cross_features.push("perry-runtime/iterator-helpers".to_string());
    }
    if ctx.uses_string_methods
        // `s[Symbol.iterator]` is a dynamic string method.
        || ctx.uses_iterators
        || ctx.uses_computed_member_keys
        || values_from_outside(ctx)
    {
        cross_features.push("perry-runtime/string-dispatch".to_string());
    }
    if ctx.uses_collections || ctx.uses_computed_member_keys || values_from_outside(ctx) {
        cross_features.push("perry-runtime/collection-dispatch".to_string());
    }
    if ctx.uses_object_statics || ctx.uses_computed_member_keys || values_from_outside(ctx) {
        cross_features.push("perry-runtime/object-statics".to_string());
    }
    // Only the closed-DOM proof rules out every read of a global.
    if !ctx.web_dom_is_closed {
        cross_features.push("perry-runtime/native-globals".to_string());
    }
    // Clone-producing APIs and worker completions share the thread codec.
    if ctx.uses_thread_codec
        || ctx.uses_worker_threads
        || ipc_channel_possible(ctx)
        || ctx.uses_global_atomics
        || super::resolves_builtins_at_run_time(ctx)
        || addon_world
        || ctx.native_module_imports.iter().any(|m| {
            matches!(
                m.as_str(),
                "worker_threads"
                    | "perry/thread"
                    | "perf_hooks"
                    | "module"
                    | "diagnostics_channel"
                    | "v8"
                    | "child_process"
            )
        })
    {
        cross_features.push("perry-runtime/thread".to_string());
    }
    // Install observation before user scheduling, even for a later require.
    if ctx
        .native_module_imports
        .iter()
        .any(|m| matches!(m.as_str(), "async_hooks" | "events"))
        || super::resolves_builtins_at_run_time(ctx)
        || addon_world
    {
        cross_features.push("perry-runtime/async-hooks".to_string());
    }
    // `mock.property` of `node:test` returns a Proxy that the runtime makes.
    if ctx.uses_proxy
        || needs_node_test(ctx)
        || super::resolves_builtins_at_run_time(ctx)
        || addon_world
    {
        cross_features.push("perry-runtime/proxy".to_string());
    }
    if ctx.uses_turnloop
        || io_module
        || ctx.uses_fetch
        || ipc_channel_possible(ctx)
        || super::resolves_builtins_at_run_time(ctx)
        || features.contains("async-runtime")
    {
        cross_features.push("perry-runtime/turnloop".to_string());
    }
    // Native return adapters, worker messages and data imports can parse JSON
    // without a JsonParse HIR node. Without a producer proof across those
    // boundaries, retain parsing even when the JS only serializes the result.
    // A closed DOM program is such a proof for UI: an unlisted producer would
    // find the parser hooks empty and silently get `undefined`.
    let json_engine = ctx.uses_json_engine
        || !ctx.native_module_imports.is_empty()
        || (ctx.needs_ui && !ctx.web_dom_is_closed)
        || ctx.needs_plugins
        || ctx.uses_worker_threads
        || ctx.uses_dynamic_import_options
        || super::resolves_builtins_at_run_time(ctx);
    let json_namespace = ctx.uses_global_json || addon_world;
    if json_engine && !json_namespace && !needs_dyn_eval {
        cross_features.push("perry-runtime/json-engine".to_string());
    }
    if ctx.uses_json_format && !json_engine && !json_namespace && !needs_dyn_eval {
        cross_features.push("perry-runtime/json-format".to_string());
    }
    // Per-namespace globalThis member tables — see perry-runtime's `global-*`.
    // A deferred dynamic-code site can reach any namespace by runtime string,
    // so force all four on there (mirrors the intl-namespace rule).
    let dynamic_code = needs_dyn_eval;
    for (used, feat) in [
        (ctx.uses_global_math, "global-math"),
        (json_namespace, "global-json"),
        (ctx.uses_global_reflect, "global-reflect"),
        (ctx.uses_global_atomics, "global-atomics"),
        (ctx.uses_global_url, "global-url"),
        (ctx.uses_global_text, "global-text"),
        (ctx.uses_global_websocket, "global-websocket"),
        (ctx.uses_global_webcrypto, "global-webcrypto"),
        (ctx.uses_global_webfetch, "global-webfetch"),
    ] {
        if used || dynamic_code {
            cross_features.push(format!("perry-runtime/{feat}"));
        }
    }
    if ctx.uses_proc_ipc
        || reaches_at_run_time(ctx, DynamicGroup::Ipc)
        || ctx.native_module_imports.contains("cluster")
        || addon_world
    {
        cross_features.push("perry-runtime/proc-ipc".to_string());
    }
    // Every Intl constructor canonicalizes its locales (CLDR aliases, RangeError
    // on grandfathered tags), so the Intl surface needs the ICU4X canonicalizer.
    if ctx.uses_intl_locale
        || ctx.uses_intl_namespace
        || reaches_at_run_time(ctx, DynamicGroup::Intl)
    {
        cross_features.push("perry-runtime/intl-locale".to_string());
    }
    if ctx.uses_intl_datetime {
        cross_features.push("perry-runtime/intl-datetime".to_string());
    }
    // Heap snapshots and `process.report` (~95 KB of JSON serializers plus the
    // `serde_json` pulled only by them): user APIs, always compiled into the
    // archive and installed only for a program that references one. The GC
    // diagnostics ride this install and are installed when one of their knobs
    // is set while compiling (`gc_diagnostics_requested`). The GC and
    // typed-feedback instruments are not installs at all: they exist only in
    // the instrumented archives (`instrumented_variant_requested`).
    if ctx.uses_diagnostics
        || gc_diagnostics_requested()
        || reaches_at_run_time(ctx, DynamicGroup::Diagnostics)
        || addon_world
    {
        cross_features.push("perry-runtime/diagnostics".to_string());
    }
    if ctx.uses_dgram {
        cross_features.push("perry-runtime/mod-dgram".to_string());
    }
    // #6468 — keep the `node:http2` constant tables (~20 KB) when source imports
    // `node:http2` or calls `process.getBuiltinModule`, whose target is only
    // known at runtime. Programs using neither path still link none of them.
    if needs_http2_constants(ctx) {
        cross_features.push("perry-runtime/mod-http2-constants".to_string());
    }
    if needs_node_test(ctx) {
        cross_features.push("perry-runtime/mod-node-test".to_string());
    }
    // #6559: a deferred dynamic-code site (`eval(...)` / `new Function(...)`
    // with a runtime body) means the binary may construct functions from
    // runtime strings — the optimized runtime must carry the dyn-eval
    // interpreter. The generated code of the schema-codegen ecosystem (ajv)
    // also leans on regex literals (`key.replace(/~/g, …)`), so the regex
    // engine rides along even when the program's own source never uses one.
    if needs_dyn_eval {
        cross_features.push("perry-runtime/dyn-eval".to_string());
        if !ctx.uses_regex {
            cross_features.push("perry-runtime/regex-engine".to_string());
        }
    }
    // mimalloc global allocator (#62): force-added on EVERY auto-optimize
    // rebuild, including size-optimized ones. Dropping it for size (~140 KB)
    // produces binaries whose console output silently vanishes / that throw
    // spurious TypeErrors: runtime pointer-classification paths assume the
    // allocator's address bands (the macOS mimalloc heap lands in a high
    // window; system-malloc allocations land elsewhere and get misread as
    // handles/non-pointers). Until value/addr_class.rs is audited for
    // system-allocator ranges, the feature stays force-on; the cfg gate in
    // perry-runtime remains for that future audit.
    cross_features.push("perry-runtime/alloc-mimalloc".to_string());
    // `#[used]` keep-alive anchors must be present on EVERY auto-optimize
    // rebuild, not just the bitcode-LTO path. The anchors pin codegen-only
    // `#[unsafe(no_mangle)] pub extern "C" fn` symbols (e.g. `js_box_release`,
    // `js_bool_box_release`, `js_closure_set_box_capture_ptr`,
    // `js_link_path_module_parent`) that are never called from within the
    // perry-runtime crate itself — only from the program's generated object
    // files. Without `#[used]`, rustc dead-code-eliminates these unreferenced
    // symbols during staticlib archive creation, so they are absent from
    // `libperry_runtime.a` and the final link fails with "Undefined symbols
    // for architecture arm64" when the program's codegen emits calls to them.
    //
    // #6917 gated the anchors behind `keepalive-anchors` (bitcode-LTO only)
    // under the assumption that "the classic link keeps every reachable
    // runtime symbol via real undefined references from the program's
    // objects." That assumption is wrong: the program's undefined references
    // can only resolve symbols that are IN the archive, and the archive
    // doesn't contain symbols that were DCE'd during archive creation.
    //
    // In a staticlib archive (`.a`) the linker only pulls in object files
    // that resolve an undefined reference, so `#[used]` anchors only become
    // `-dead_strip` roots when their object file is pulled in — i.e. when
    // the program actually references a symbol from that unit. The size
    // regression is therefore limited to the transitive callees of symbols
    // the program uses (which would be kept anyway), not the entire runtime
    // surface. Re-enable unconditionally; the bitcode-LTO path already did.
    cross_features.push("perry-runtime/keepalive-anchors".to_string());
    // Compile OUT perry-runtime's no-op fetch stubs (`js_fetch_with_options` /
    // `js_headers_new` / `js_request_new`, gated `#[cfg(not(feature =
    // "external-fetch-symbols"))]`) whenever the program uses fetch — perry-stdlib's
    // `web-fetch` then supplies the REAL impls. Without this both the stub
    // (perry-runtime) and the real (perry-stdlib) symbols exist; on the fresh build
    // path the stub has won the link and returned garbage the caller derefs ->
    // SIGSEGV in `js_object_get_class_id`. Enabling the feature drops the stubs from
    // libperry_runtime.a so only the real symbols remain.
    if ctx.uses_fetch || ctx.uses_global_webfetch {
        cross_features.push("perry-runtime/external-fetch-symbols".to_string());
    }
    cross_features
}
