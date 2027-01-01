//! Module-entry function emission. Split out of `codegen.rs` (now `codegen/mod.rs`).

use crate::codegen::entry::module_init::InitTables;
use crate::collectors::hir_facts::RegionFactInputs;
use std::collections::{HashMap, HashSet};

use anyhow::{Context, Result};
use perry_hir::Module as HirModule;

use crate::expr::FnCtx;
use crate::module::LlModule;
use crate::stmt;
use crate::strings::StringPool;
use crate::types::{DOUBLE, I8, I32, I64, PTR, VOID};

use super::helpers::{
    emit_namespace_populator, enable_module_init_shadow_frame, init_static_fields_early,
    is_macos_triple, write_barriers_enabled,
};
use super::opts::CrossModuleCtx;

#[path = "entry/event_loop.rs"]
mod event_loop;
use event_loop::emit_event_loop_liveness;

mod async_module;
mod folded_owners;
mod module_frame;
mod module_init;
pub(super) mod ns_populate;
mod shims;
use shims::{collect_entry_env_literals, emit_plugin_abi_shim};

fn emit_script_global_function_decls(ctx: &mut FnCtx<'_>, hir: &HirModule) {
    for (name, fid) in &hir.script_global_functions {
        if ctx.block().is_terminated() {
            break;
        }
        let func_name = match ctx.func_names.get(fid) {
            Some(n) => n.clone(),
            None => continue,
        };
        let wrap_body = format!("__perry_wrap_{}", func_name);
        let key_idx = ctx.strings.intern(name);
        let key_handle_global = format!("@{}", ctx.strings.entry(key_idx).handle_global);
        let blk = ctx.block();
        let global_box = blk.call(DOUBLE, "js_get_global_this", &[]);
        let obj_raw = crate::expr::unbox_to_i64(blk, &global_box);
        let wrap_info = blk.fn_info_ref(&wrap_body);
        let closure_handle = blk.call(I64, "js_closure_alloc_singleton", &[(PTR, &wrap_info)]);
        let closure_box = crate::expr::nanbox_pointer_inline(blk, &closure_handle);
        let key_box = blk.load(DOUBLE, &key_handle_global);
        let key_raw = crate::expr::unbox_to_i64(blk, &key_box);
        // #5833: GlobalDeclarationInstantiation's `CreateGlobalFunctionBinding`
        // runs with `D = false` for a Script (only sloppy-eval's Annex B.3.3.3
        // path uses `D = true`), so the reflected property must be
        // non-configurable — a plain `js_object_set_field_by_name` created it
        // configurable, failing `verifyProperty(this, name, {configurable:
        // false})` (test262 `language/global-code/decl-func.js`).
        blk.call_void(
            "js_object_set_field_by_name_nonconfigurable",
            &[(I64, &obj_raw), (I64, &key_raw), (DOUBLE, &closure_box)],
        );
    }
}

/// Emit the early global-object bindings for Script-level `var`s and Annex B
/// block-nested top-level function declarations —
/// `globalThis[name] = undefined`, as a non-configurable own property.
///
/// GlobalDeclarationInstantiation's `CreateGlobalVarBinding` (B.3.3.2 step
/// 5.b.i) runs for these names before any top-level statement executes, so
/// the property must already be observable — with value `undefined` — ahead
/// of the statement that later assigns the real value. The HIR reflection
/// pass keeps subsequent writes synchronized; this prelude establishes the
/// descriptor it must preserve (test262 `language/eval-code/*/
/// var-env-var-init-global-exstng` and Annex B global-init cases).
fn emit_annexb_global_undefined_decls(ctx: &mut FnCtx<'_>, hir: &HirModule) {
    if hir.annexb_global_undefined_names.is_empty() {
        return;
    }
    let undef = crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
    for name in &hir.annexb_global_undefined_names {
        if ctx.block().is_terminated() {
            break;
        }
        let key_idx = ctx.strings.intern(name);
        let key_handle_global = format!("@{}", ctx.strings.entry(key_idx).handle_global);
        let blk = ctx.block();
        let global_box = blk.call(DOUBLE, "js_get_global_this", &[]);
        let obj_raw = crate::expr::unbox_to_i64(blk, &global_box);
        let key_box = blk.load(DOUBLE, &key_handle_global);
        let key_raw = crate::expr::unbox_to_i64(blk, &key_box);
        blk.call_void(
            "js_object_set_field_by_name_nonconfigurable",
            &[(I64, &obj_raw), (I64, &key_raw), (DOUBLE, &undef)],
        );
    }
}

/// For **non-entry modules**: emits `void <prefix>__init()` that runs the
/// non-entry module's string pool init followed by its top-level
/// statements. The entry module's main calls these via the
/// `non_entry_module_prefixes` list.
///
/// Each module gets its OWN string pool init function
/// (`__perry_init_strings_<prefix>`) so multiple modules in the same
/// program don't collide on the symbol name.
/// Node evaluates the entry as an ES module: its declared format (extension or
/// package.json `"type"`) when it has one, else module syntax (import/export
/// or top-level await), Node's detection. A CommonJS file the driver wrapped
/// carries a synthetic import and export but stays CommonJS (#9412).
pub(super) fn entry_evaluates_as_esm(hir: &HirModule, cross_module: &CrossModuleCtx) -> bool {
    !crate::collectors::is_cjs_wrapped_module(hir)
        && cross_module.app_metadata.entry_declared_esm.unwrap_or(
            !hir.imports.is_empty() || !hir.exports.is_empty() || hir.has_top_level_await,
        )
}

/// The module tables the entry of a module reads.
pub(crate) struct EntryTables<'a> {
    pub(crate) func_names: &'a HashMap<u32, String>,
    pub(crate) strings: &'a mut StringPool,
    pub(crate) classes: &'a HashMap<String, &'a perry_hir::Class>,
    pub(crate) methods: &'a HashMap<(String, String), String>,
    pub(crate) module_globals: &'a HashMap<u32, String>,
    pub(crate) import_function_prefixes: &'a HashMap<String, String>,
    pub(crate) enums: &'a crate::EnumTable,
    pub(crate) static_field_globals: &'a HashMap<(String, String), String>,
    pub(crate) class_ids: &'a HashMap<String, u32>,
    pub(crate) func_signatures: &'a HashMap<u32, (usize, bool, bool)>,
    pub(crate) func_synthetic_arguments: &'a std::collections::HashSet<u32>,
    pub(crate) module_prefix: &'a str,
    pub(crate) is_entry: bool,
    pub(crate) non_entry_module_prefixes: &'a [String],
    pub(crate) module_boxed_vars: &'a std::collections::HashSet<u32>,
    pub(crate) closure_rest_params: &'a HashMap<u32, usize>,
    pub(crate) cross_module: &'a CrossModuleCtx<'a>,
}

/// Pointers, lengths, count, default locale and currencies of the table.
type I18nStartup = (String, String, usize, usize, Option<(String, usize)>);

pub(super) fn compile_module_entry(
    llmod: &mut LlModule,
    hir: &HirModule,
    EntryTables {
        func_names,
        strings,
        classes,
        methods,
        module_globals,
        import_function_prefixes,
        enums,
        static_field_globals,
        class_ids,
        func_signatures,
        func_synthetic_arguments,
        module_prefix,
        is_entry,
        non_entry_module_prefixes,
        module_boxed_vars,
        closure_rest_params,
        cross_module,
    }: EntryTables<'_>,
    output_type: &str,
    // [`super::CompileOptions::permanent_image`]: whether the namespace has a
    // layout (`layout_desc::namespace_layout`).
    permanent_image: bool,
    // Issue #100: parallel-to-`cross_module.namespace_entries` list of
    // `(string_constant_global_name, byte_len)` for each export-key.
    // The populator emits one `getelementptr` per key into the stack
    // keys array — `byte_len` becomes the corresponding entry in the
    // key-lengths array passed to `js_create_namespace`. Empty when
    // this module is not a dynamic-import target.
    namespace_key_globals: &[(String, usize)],
    // R: the entry's `main` carries the runtime layouts it reaches.
    realm_reach: Option<&perry_hir::realm_reach::RealmReach>,
) -> Result<()> {
    let browser_eval = hir.browser_code_type.is_some();
    // A native worker image (`--native-worker-image`) is the one browser image
    // with per-agent module state: a browser Script entry with no dependency
    // modules, started by its host once per worker agent through the browser
    // entry, never Perry's worker entry ABI.
    let native_worker_image =
        is_native_worker_image(llmod, hir, is_entry, non_entry_module_prefixes.is_empty());
    if browser_eval {
        anyhow::ensure!(
            cfg!(feature = "native-frontend-host"),
            "Browser eval V2 requires native-frontend-host"
        );
        anyhow::ensure!(
            matches!(output_type, "staticlib" | "dylib"),
            "Browser eval V2 requires library output"
        );
        // The V2 entry calls each dependency's `__eval_v2` directly: no entry
        // runs inside the guarded initializer (worker, top-level await) and no
        // module is reached through a lazy `__init` (dynamic or deferred import).
        anyhow::ensure!(
            (!llmod.program_has_worker || native_worker_image)
                && !cross_module.program_has_tla
                && !cross_module.is_dynamic_import_target
                && cross_module.dynamic_import_path_to_prefix.is_empty()
                && cross_module.deferred_module_prefixes.is_empty(),
            "Browser eval V2 does not support worker/top-level-await/dynamic-import/deferred-import entry ABI"
        );
        anyhow::ensure!(
            is_entry || hir.browser_code_type == Some(perry_hir::BrowserCodeType::Module),
            "A browser Script cannot be a dependency module"
        );
    }
    let strings_init_name = format!("__perry_init_strings_{}", module_prefix);

    // #1088 — staticlib output is functionally identical to dylib at the
    // codegen layer: both expose `perry_module_init` instead of `main`, both
    // skip the embedded event loop (host drives it), both skip the
    // app-group/geisterhand init that only makes sense for a stand-alone
    // executable. The variable name stays for diff hygiene with the
    // historical dylib-only branches downstream.
    let is_dylib = output_type == "dylib" || output_type == "staticlib";
    // A worker image is force-loaded into its host link next to the
    // application image, which owns the one anchor; nothing pulls its members
    // in by name, and its installer object defines no anchor (WIMG4).
    let has_native_staticlib_anchor =
        staticlib_asset_anchor_enabled(output_type, &llmod.target_triple) && !native_worker_image;

    // A worker evaluates the program entry as a module on its own thread.
    // Share the ordinary initializer (including its per-thread guard and
    // dependency walk) with main instead of giving the entry a no-op stub.
    // The same for a program that may take an uncaught error: its module
    // bodies run in a function of their own, which `js_run_entry` leaves when
    // one throws, and `main` goes on to the event loop.
    let trapped_entry =
        is_entry && evaluates_under_trap(hir, cross_module, is_dylib || browser_eval);
    let body_frame = is_entry && body_has_own_frame(hir, cross_module, is_dylib || browser_eval);
    let entry_in_init = is_entry
        && ((llmod.program_has_worker && !native_worker_image)
            || cross_module.program_has_tla
            || body_frame);
    // `main` does everything around such a body itself, in the same order as
    // around an inlined one: a dependency that reaches the entry's `__init`
    // finds the entry started.
    let direct_body =
        body_frame && !trapped_entry && !llmod.program_has_worker && !cross_module.program_has_tla;
    // Whether `main` starts and ends the entry's evaluation, and not `__init`.
    let main_evaluates_entry = !entry_in_init || direct_body;
    // `main` starts the evaluation through `<prefix>__entry_start`, which holds
    // the dependencies too. The async records do this in the runtime.
    let entry_start = !main_evaluates_entry && !cross_module.program_has_tla;
    // Image run (`PERRY_SNAP_IMAGE_RUN` set while compiling): a plain program
    // only; one with top-level await or a worker has no image.
    let snap_image = crate::stubs::snap_image_run() && !entry_in_init;
    // CTEVAL (`PERRY_CTEVAL`, the driver installs the collector only for a
    // plain host program): the runner takes over here when the run asks. It
    // traps each module body and exits before `js_run_entry`, so an error at
    // build time reaches no listener of the program.
    let cteval = super::cteval::active().is_some()
        && (main_evaluates_entry || (trapped_entry && !llmod.program_has_worker));
    if !is_entry || entry_in_init {
        module_init::compile_module_init(
            llmod,
            hir,
            InitTables {
                func_names,
                strings,
                classes,
                methods,
                module_globals,
                import_function_prefixes,
                enums,
                static_field_globals,
                class_ids,
                func_signatures,
                func_synthetic_arguments,
                module_prefix,
                is_entry,
                main_only_body: direct_body || (trapped_entry && !llmod.program_has_worker),
                module_boxed_vars,
                closure_rest_params,
                cross_module,
            },
            output_type,
            permanent_image,
            namespace_key_globals,
        )?;
    }

    if is_entry {
        // Pre-declare each non-entry module's init function as an
        // extern so the entry main can call them. The actual definition
        // lives in the OTHER module's compiled .o file; the linker
        // resolves the symbols at link time.
        for prefix in non_entry_module_prefixes {
            if browser_eval {
                llmod.declare_function(&format!("{prefix}__eval_v2"), DOUBLE, &[I64]);
            } else {
                llmod.declare_function(&format!("{}__init", prefix), VOID, &[]);
            }
            llmod.declare_function(&format!("__perry_prepare_literals_{}", prefix), VOID, &[]);
        }
        if is_entry && cteval {
            llmod.declare_function("js_cteval_enter", VOID, &[PTR]);
            llmod.declare_function(super::cteval::RUNNER, VOID, &[]);
        }
        if is_entry && snap_image {
            llmod.declare_function("js_snap_image_begin", VOID, &[PTR, PTR, PTR, PTR]);
            llmod.declare_function("js_snap_image_cut", VOID, &[]);
            if !std::env::var_os("PERRY_SNAP_CENSUS").is_some_and(|v| !v.is_empty()) {
                for anchor in crate::stubs::SNAP_TLS_ANCHORS {
                    llmod.add_external_tls_global(anchor, "i8", "localexec");
                }
            }
        }
        if std::env::var_os("PERRY_SNAP_CENSUS").is_some_and(|v| !v.is_empty()) {
            llmod.declare_function("js_snap_entry_body", VOID, &[]);
            llmod.declare_function("js_snap_tls_program", VOID, &[PTR, PTR, PTR, PTR]);
            for anchor in crate::stubs::SNAP_TLS_ANCHORS {
                llmod.add_external_tls_global(anchor, "i8", "localexec");
            }
            if !main_evaluates_entry {
                llmod.declare_function("js_snap_entry_module", VOID, &[I32]);
            }
        }
        // Issue #753: emit a no-op `<entry_prefix>__init` stub so the
        // dispatch site in some other module that does `await
        // import("./entry.ts")` resolves at link time. The entry
        // module's actual body runs in `main`, not in a separate
        // `__init` — the stub exists purely to satisfy the dispatch's
        // unconditional init call. The namespace populator at the
        // tail of `main` (when `cross_module.namespace_entries` is
        // non-empty) is what makes the entry observable through the
        // dynamic-import namespace; the stub does no work.
        // The target of an `import()` defines its `__ns_populate` with the
        // body and builds the namespace ahead of the dependencies.
        if !entry_in_init && !browser_eval {
            let mut stubs = vec![format!("{module_prefix}__init")];
            if ns_populate::before_evaluation(cross_module) {
                ns_populate::declare_guard(llmod, module_prefix);
            } else {
                stubs.push(format!("{module_prefix}__ns_populate"));
            }
            for stub_name in stubs {
                let stub = llmod.define_function(&stub_name, VOID, vec![]);
                let _ = stub.create_block("entry");
                stub.block_mut(0).unwrap().ret_void();
            }
        }

        // Two-phase realm (the default; `PERRY_REALM_TWO_PHASE=0` is off):
        // the entry module defines the runtime's three link-time hooks (weak
        // in the runtime), so the runtime's own readers of a phase-A
        // intrinsic call the core entry and the full entry can complete a
        // core-only realm, with no mode test on any call; a program compiled
        // with the switch off defines none of them and does not link the
        // two-phase path.
        if crate::expr::property_get::globalget::realm_two_phase() {
            for (hook, target) in [
                ("perry_realm_core_entry", "js_get_global_core"),
                ("perry_realm_complete", "js_realm_complete"),
            ] {
                let f = llmod.define_function(hook, DOUBLE, vec![]);
                let _ = f.create_block("entry");
                let blk = f.block_mut(0).unwrap();
                let value = blk.call(DOUBLE, target, &[]);
                blk.ret(DOUBLE, &value);
            }
            let f = llmod.define_function(
                "perry_realm_family_phase",
                VOID,
                vec![(I32, "%identity".to_string())],
            );
            let _ = f.create_block("entry");
            let blk = f.block_mut(0).unwrap();
            blk.call_void("js_realm_family_phase", &[(I32, "%identity")]);
            blk.ret_void();
        }

        // For dylib output, emit `void perry_module_init()` instead of
        // `int main()`. The host process calls this once after dlopen to
        // initialize the GC, string pools, module globals (including GC
        // root registration), and run top-level statements. Without this,
        // module-level Maps/Arrays would never be registered as GC roots
        // and the first GC cycle after connect() would free them (issue #54).
        let birth_table_base = llmod.birth_table_counter;
        let buffer_alias_scopes = llmod.buffer_alias_scope_allocator();
        // Declare `perry_geisterhand_start` BEFORE `main` is created — once
        // `main` holds a mutable borrow on `llmod`, no further
        // `llmod.declare_function` calls are allowed. Inline (not in
        // `runtime_decls`) because most builds don't link geisterhand.
        if cross_module.needs_geisterhand && !is_dylib {
            llmod.declare_function("perry_geisterhand_start", VOID, &[I32]);
        }
        // A static archive does not extract members that contain only
        // constructors. Keep Perry's generated embedded-asset and feature
        // installer objects in the final host link by making the module entry
        // reference their anchors.
        if has_native_staticlib_anchor {
            llmod.declare_function("perry_embedded_assets_link_anchor", VOID, &[]);
            llmod.declare_function(crate::stubs::FEATURE_INSTALLS_LINK_ANCHOR, VOID, &[]);
        }
        // #1178 — bake `[ios] app_group` from perry.toml into a single
        // `perry_app_group_init(ptr, len)` call at the top of `main`,
        // before any user code runs (and before any `appGroupSet/Get/
        // Delete` site could fire). Skipped entirely when the manifest
        // doesn't configure a suite, so non-App-Group apps pay no extra
        // bytes. Allocated up-front while `llmod` is still mutable —
        // `main` claims the borrow below.
        let app_group_init: Option<(String, usize)> = if is_dylib {
            None
        } else {
            cross_module
                .app_metadata
                .app_group
                .as_deref()
                .filter(|s| !s.is_empty())
                .map(|suite| llmod.add_string_constant(suite))
        };
        // The `perry.update` blob (Phase B): one string constant plus one
        // `perry_update_notify_startup(ptr, len)` call at the top of `main`, so
        // a configured app checks for its own updates without its author
        // writing a version check. Emitted ONLY when the project configures the
        // block — a binary with no update settings must be byte-identical to
        // one built before this existed, which `entry.rs`'s absence test pins.
        //
        // Skipped for a dylib for the same reason `app_group` is: there is no
        // `main` to put a prelude in, so the call would reference a startup
        // path that does not exist here.
        let update_init: Option<(String, usize)> = if is_dylib {
            None
        } else {
            cross_module
                .app_metadata
                .update_config
                .as_deref()
                .filter(|s| !s.is_empty())
                .map(|blob| llmod.add_string_constant(blob))
        };
        let text_rule = (!is_dylib)
            .then_some(cross_module.app_metadata.text_rule.as_deref())
            .flatten()
            .map(|texts| llmod.add_string_constant(texts));
        // Perry executables have no separate runtime script argument, so the
        // compiler embeds the canonical entry module path and gives it to the
        // runtime before user/module initialization. This preserves argv[0]
        // as the executable while making argv[1] the TypeScript entry path,
        // as Node/Bun code (including the canonical direct-execution guard)
        // expects.
        let process_entry_path: Option<(String, usize)> = if is_dylib {
            None
        } else {
            cross_module
                .app_metadata
                .entry_source_path
                .as_deref()
                .filter(|path| !path.is_empty())
                .map(|path| llmod.add_string_constant(&perry_hir::source_remap::baked_path(path)))
        };
        // i18n startup init: when the project configures `[i18n]`, bake the
        // configured locale-code list (and the optional `[i18n.currencies]`
        // map) into `main`'s prelude as a single `perry_i18n_init` call —
        // this registers the locale registry the plural rules and format
        // wrappers read, and eagerly resolves the runtime locale index at
        // startup instead of leaving it pinned to the default row. Non-i18n
        // projects (`cross_module.i18n` is `None`) emit nothing. Constants
        // and raw ptr/len arrays are allocated up-front while `llmod` is
        // still mutable — `main` claims the borrow below.
        //
        // (ptrs_global, lens_global, count, default_idx, currencies_const)
        let i18n_startup: Option<I18nStartup> = if is_dylib {
            None
        } else {
            cross_module
                .i18n
                .as_ref()
                .filter(|i| !i.locale_codes.is_empty())
                .map(|i18n| {
                    let mut ptr_elems: Vec<String> = Vec::new();
                    let mut len_elems: Vec<String> = Vec::new();
                    for code in &i18n.locale_codes {
                        let (name, len) = llmod.add_string_constant(code);
                        ptr_elems.push(format!("ptr @{}", name));
                        len_elems.push(format!("i32 {}", len));
                    }
                    let count = i18n.locale_codes.len();
                    let ptrs_global = "__perry_i18n_locale_ptrs".to_string();
                    let lens_global = "__perry_i18n_locale_lens".to_string();
                    llmod.add_raw_global(format!(
                        "@{} = private unnamed_addr constant [{} x ptr] [{}]",
                        ptrs_global,
                        count,
                        ptr_elems.join(", ")
                    ));
                    llmod.add_raw_global(format!(
                        "@{} = private unnamed_addr constant [{} x i32] [{}]",
                        lens_global,
                        count,
                        len_elems.join(", ")
                    ));
                    let currencies = if i18n.currencies.is_empty() {
                        None
                    } else {
                        let joined = i18n
                            .currencies
                            .iter()
                            .map(|(l, c)| format!("{}={}", l, c))
                            .collect::<Vec<_>>()
                            .join(",");
                        Some(llmod.add_string_constant(&joined))
                    };
                    (
                        ptrs_global,
                        lens_global,
                        count,
                        i18n.default_locale_idx,
                        currencies,
                    )
                })
        };
        // Rule R-MODULE-INDEX: every module a runtime `require(absolutePath)`
        // may load (the Deferred `.next/server/**` modules, the
        // `perry.compilePackages` modules, the on-demand CommonJS modules of a
        // program that is not closed) is one row of ONE constant program
        // table, `[N x { ptr path, i64 len, ptr init }]`, rows sorted by baked
        // path bytes and one row per path. `main` / `perry_module_init` hands
        // it to the runtime in one call (below): startup builds, hashes and
        // inserts no name; the runtime finds a row by binary search only when
        // a path is looked up. Library entries need the table as executables
        // do: a production Next App Route reaches its webpack chunks through
        // runtime-computed `require(absolutePath)` after `perry_module_init`.
        let path_module_table: Option<(String, usize)> = {
            let mut rows: Vec<(std::borrow::Cow<'_, str>, &str)> = cross_module
                .nextjs_path_init_modules
                .iter()
                .chain(cross_module.lazy_path_init_modules.iter())
                .map(|(path, prefix)| (perry_hir::source_remap::baked_path(path), prefix.as_str()))
                .collect();
            rows.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
            rows.dedup_by(|later, first| later.0 == first.0);
            if rows.is_empty() {
                None
            } else {
                let mut init = String::new();
                for (i, (path, prefix)) in rows.iter().enumerate() {
                    let (const_name, byte_len) = llmod.add_string_constant(path);
                    if i > 0 {
                        init.push_str(", ");
                    }
                    init.push_str(&format!(
                        "{{ ptr, i64, ptr }} {{ ptr @{const_name}, i64 {byte_len}, ptr @{prefix}__init }}"
                    ));
                }
                let name = format!("{module_prefix}__perry_path_module_table");
                llmod.add_raw_global(format!(
                    "@{name} = private constant [{} x {{ ptr, i64, ptr }}] [{init}]",
                    rows.len()
                ));
                Some((name, rows.len()))
            }
        };
        // Worker entries: `(path constant, byte_len, init symbol)`, registered
        // below before any module init so every way of constructing a Worker
        // can find a compiled entry by its path.
        let worker_entry_inits: Vec<(String, usize, String)> = if cross_module.needs_stdlib {
            crate::codegen::worker_entries()
                .iter()
                .filter(|(_, prefix)| {
                    prefix == module_prefix || non_entry_module_prefixes.contains(prefix)
                })
                .map(|(path, prefix)| {
                    let (cn, len) =
                        llmod.add_string_constant(&perry_hir::source_remap::baked_path(path));
                    // A program with worker entries always has thread-local
                    // init guards (`program_has_worker`), so the guarded
                    // wrapper runs once per thread.
                    let init = if cross_module.program_has_tla {
                        format!("{prefix}__async_entry")
                    } else {
                        format!("{prefix}__init")
                    };
                    if cross_module.program_has_tla {
                        llmod.declare_function(&init, VOID, &[]);
                    }
                    (cn, len, init)
                })
                .collect()
        } else {
            Vec::new()
        };
        // `PERRY_DEBUG_INIT` is a startup-order diagnostic, so keep all of its
        // emitted code in the entry object.  The old implementation put a
        // `puts("INIT: <prefix>")` in every non-entry module body, which made
        // enabling the diagnostic invalidate every object in a large source
        // graph.  OpenCode's 7k-module graph consequently needed a full LLVM
        // rebuild just to identify one failing initializer.  Parallel to the
        // eager call list below, these constants let the entry print the next
        // initializer before dispatching it while every dependency object
        // remains byte-for-byte reusable.
        let debug_init_chain: Vec<String> = if std::env::var_os("PERRY_DEBUG_INIT").is_some() {
            let constants = non_entry_module_prefixes
                .iter()
                .map(|prefix| llmod.add_string_constant(&format!("INIT: {}\0", prefix)).0)
                .collect();
            llmod.declare_function("puts", I32, &[PTR]);
            constants
        } else {
            Vec::new()
        };
        if entry_start {
            define_entry_start(llmod, hir, cross_module, module_prefix, |blk| {
                for (index, prefix) in non_entry_module_prefixes.iter().enumerate() {
                    if cross_module.deferred_module_prefixes.contains(prefix) {
                        continue;
                    }
                    if let Some(const_name) = debug_init_chain.get(index) {
                        blk.call_void("puts", &[(PTR, &format!("@{const_name}"))]);
                    }
                    blk.call_void(&format!("{prefix}__init"), &[]);
                }
            });
        }
        let dynamic_layouts = crate::layout_ordinals::dynamic_layouts();
        if dynamic_layouts {
            // No seed unit: the image names the runtime's empty program table.
            llmod.add_raw_global(format!(
                "@{} = external constant i8",
                perry_abi::EMPTY_PROGRAM_TABLE_SYMBOL
            ));
        } else {
            llmod.add_raw_global("@perry_static_seeds = external constant i8".to_string());
        }
        // A library image names its layout image with a stable external symbol
        // (`perry_program_layout_image_v1`): a host that initializes the runtime
        // before `perry_module_init` binds it with `js_gc_init_with_layouts`
        // before any runtime state exists. An executable keeps it private, and
        // so does a dynamic-layout image: it is catalog-only, the host binds
        // the one application image that owns the program rows.
        let layout_image = if is_dylib && !dynamic_layouts {
            "perry_program_layout_image_v1"
        } else {
            "perry_layout_image"
        };
        llmod.add_raw_global(format!(
            "@{layout_image} = {} constant {{ i32, i32, i32, i32, ptr }} {}, align 8",
            if is_dylib && !dynamic_layouts {
                ""
            } else {
                "private"
            },
            crate::layout_ordinals::image_initializer()
        ));
        let layout_image_ref = format!("@{layout_image}");
        // WRT step 1: the realm image's test fixture (a compile-time knob).
        let realm_fixture = crate::codegen::realm_image::test_fixture_requested()
            .then(|| crate::codegen::realm_image::emit_test_fixture(llmod));
        // WRT3p-A1: the descriptor and key list of every runtime layout R
        // reaches (DESIGN §3.2 item 9). The runtime retains none.
        let runtime_layout_fixups = match realm_reach {
            Some(reach) => {
                crate::codegen::realm_image::layouts::emit_program_runtime_layouts(llmod, reach)
                    .map_err(|error| anyhow::anyhow!("runtime layouts: {error}"))?
            }
            None => {
                crate::codegen::realm_image::layouts::define_unreached_runtime_layouts(
                    llmod,
                    |_| false,
                );
                Vec::new()
            }
        };
        const LAYOUT_TAGS: &str = "perry_runtime_layout_tags";
        if !runtime_layout_fixups.is_empty() {
            crate::codegen::realm_image::define_tag_fixup_function(
                llmod,
                LAYOUT_TAGS,
                &runtime_layout_fixups,
            );
        }
        let fixes_words = crate::layout_ordinals::word_cells::define_fix_function(llmod);
        let entry_name = if browser_eval {
            super::native_browser_entry::name(module_prefix, true)
        } else if is_dylib {
            "perry_module_init".to_string()
        } else {
            std::env::var("PERRY_ENTRY_SYMBOL").unwrap_or_else(|_| "main".to_string())
        };
        if !entry_in_init {
            module_frame::record(
                llmod,
                hir,
                &entry_name,
                cross_module.app_metadata.module_source_path.as_deref(),
            );
        }
        // The members the program calls directly, for the guard `main` arms.
        let direct_members = perry_hir::builtin_write_flag::direct_members();
        let direct_members_len = direct_members.len();
        if direct_members_len > 0 {
            llmod.add_raw_global(format!(
                "@__perry_direct_builtin_members = private unnamed_addr constant [{} x i8] {}",
                direct_members_len + 1,
                crate::expr::typed_feedback::escape_bytes_for_llvm_ir(direct_members.as_bytes())
            ));
        }
        let main = if browser_eval {
            llmod.define_function(
                "perry_module_eval_v2",
                DOUBLE,
                vec![(I64, super::native_browser_entry::RECEIVER.into())],
            )
        } else if is_dylib {
            llmod.define_function("perry_module_init", VOID, vec![])
        } else {
            // Allow the host build to override the C entry symbol. On arm64_32
            // watchOS we can't rename `_main → __perry_user_main` after the
            // fact (rust-objcopy's MachOWriter crashes on arm64_32 objects), so
            // we emit the final symbol directly. Pass e.g. `_perry_user_main`
            // (the leading underscore yields Mach-O `__perry_user_main`, which
            // the Swift `@main` shell references via @_silgen_name).
            let entry_name =
                std::env::var("PERRY_ENTRY_SYMBOL").unwrap_or_else(|_| "main".to_string());
            let params = if main_takes_argv(&entry_name, &cross_module.target_triple) {
                vec![(I32, MAIN_ARGC.to_string()), (PTR, MAIN_ARGV.to_string())]
            } else {
                vec![]
            };
            llmod.define_function(&entry_name, I32, params)
        };
        let hands_argv = main.params.len() == 2;
        main.startup = true;
        // The entry module's own body runs on the main thread only.
        main.set_thread_guards(None);
        main.add_pre_return_void_call("js_typed_feedback_maybe_dump_trace");
        let _ = main.create_block("entry");
        if has_native_staticlib_anchor {
            let entry = main.block_mut(0).unwrap();
            entry.call_void("perry_embedded_assets_link_anchor", &[]);
            entry.call_void(crate::stubs::FEATURE_INSTALLS_LINK_ANCHOR, &[]);
        }
        if crate::verify_facts::enabled() {
            main.block_mut(0)
                .unwrap()
                .call_void("perry_verify_facts_init", &[]);
        }
        // The family claim: the families the facts say are never created or
        // observed, for the instrumented runtime's witnesses.
        if crate::verify_facts::family_claims_on() && cross_module.wpfacts.family_never.get() != 0 {
            let site = crate::verify_facts::raw_entry_site(
                "__perry_family",
                "main",
                crate::verify_facts::Fact::Family,
                "family_reach",
            );
            main.block_mut(0).unwrap().call_void(
                "perry_verify_facts_families",
                &[
                    (
                        I64,
                        &(cross_module.wpfacts.family_never.get() as i64).to_string(),
                    ),
                    (I64, &site.pointer),
                    (I64, site.len.as_deref().unwrap()),
                ],
            );
        }
        {
            let blk = main.block_mut(0).unwrap();
            // argc/argv go to the runtime first: Rust's `std::env::args` is
            // empty on musl and bionic, because a Perry `main` bypasses
            // `lang_start` (see `js_set_process_args`). It precedes every
            // other startup call, so any reader of argv sees them.
            if hands_argv {
                blk.call_void("js_set_process_args", &[(I32, MAIN_ARGC), (PTR, MAIN_ARGV)]);
            }
            // SNAP census: the program's TLS slots lie between the anchors the
            // driver links before and after the program objects; the runner
            // protects those pages only (never runtime thread-locals).
            if std::env::var_os("PERRY_SNAP_CENSUS").is_some_and(|v| !v.is_empty()) {
                let a = crate::stubs::SNAP_TLS_ANCHORS.map(|n| format!("@{n}"));
                blk.call_void(
                    "js_snap_tls_program",
                    &[(PTR, &a[0]), (PTR, &a[1]), (PTR, &a[2]), (PTR, &a[3])],
                );
            }
            if let Some((const_name, byte_len)) = process_entry_path.as_ref() {
                let path_ptr = format!("@{}", const_name);
                let len_str = byte_len.to_string();
                blk.call_void(
                    "js_set_process_entry_path",
                    &[(PTR, path_ptr.as_str()), (I32, len_str.as_str())],
                );
            }
            // Apple pointer tags the emitted key lists cannot carry statically,
            // stored before the first birth can read a list.
            if !runtime_layout_fixups.is_empty() {
                blk.call_void(LAYOUT_TAGS, &[]);
            }
            // The runtime reads the first word when it binds the image.
            // `mark_entry_init_boundary` below must stay after this call:
            // `entry_init_load_global` splices main's cached loads of shape
            // ids and header images in at that boundary, and above the
            // fix-up they would cache the poison.
            if fixes_words {
                blk.call_void(crate::layout_ordinals::word_cells::FIX_FUNCTION, &[]);
            }
            // Two-phase realm: tell the runtime before anything can touch a
            // realm (an atomic store). Check mode poisons phase-B slots.
            if crate::expr::property_get::globalget::realm_two_phase() {
                let poison = if crate::verify_facts::enabled() {
                    "1"
                } else {
                    "0"
                };
                blk.call_void("js_realm_two_phase", &[(I32, poison)]);
            }
            blk.call_void(
                "js_gc_init_with_layouts",
                &[(PTR, layout_image_ref.as_str())],
            );
            blk.call_void(
                "perry_array_iteration_init",
                &[(
                    I32,
                    &crate::expr::array_program_facts(&cross_module.wpfacts).to_string(),
                )],
            );
            // Design step 4: mint the program's static literal ids in this
            // agent before any module init or user code (the seed unit the
            // driver links registers the function; none = a no-op).
            blk.call_void("js_shape_run_static_seed", &[]);
            if let Some(fixture) = realm_fixture.as_ref() {
                crate::codegen::realm_image::emit_test_fixture_install(blk, fixture);
            }
            // DECISIONS 217: the runtime's [[Set]] funnels check a copied or
            // converted `"__proto__"` key unless the flag is on.
            if !crate::expr::proto_key_guard::allowed() {
                blk.call_void("js_proto_key_guard_arm", &[]);
            }
            // The native libraries linked in can write the environment.
            if !cross_module.ffi_signatures.is_empty() {
                blk.call_void("js_process_note_foreign_code", &[]);
            }
            if crate::function::program_growing_strings_off() {
                blk.call_void("js_growing_strings_off", &[]);
            }
            if direct_members_len > 0 {
                blk.call_void(
                    "js_builtin_write_guard_arm",
                    &[
                        (PTR, "@__perry_direct_builtin_members"),
                        (I64, &direct_members_len.to_string()),
                    ],
                );
            }
            if write_barriers_enabled() {
                blk.call_void("js_gc_write_barriers_emitted", &[(I32, "1")]);
            } else {
                blk.call_void("js_gc_write_barriers_omitted", &[]);
            }
            // macOS `.app` assets live in `Contents/Resources/`, but a Finder
            // launch starts at CWD=`/`. chdir there before any user code or
            // native engine init so relative asset paths (`assets/...`) resolve.
            // No-op on non-macOS and on non-bundle binaries (see the runtime fn).
            // Emitted only for macOS triples (#4856): the runtime fn is a no-op
            // everywhere else anyway, and referencing it from every `main` made
            // iOS/tvOS links depend on non-macOS runtime archives carrying a
            // macOS-only symbol — a stale cross runtime then failed the link
            // with `undefined symbol: _perry_macos_bundle_chdir`.
            if is_macos_triple(&cross_module.target_triple) {
                blk.call_void("perry_macos_bundle_chdir", &[]);
            }
            if let Some((const_name, byte_len)) = app_group_init.as_ref() {
                let suite_ptr = format!("@{}", const_name);
                let len_str = byte_len.to_string();
                blk.call_void(
                    "perry_app_group_init",
                    &[(PTR, suite_ptr.as_str()), (I32, len_str.as_str())],
                );
            }
            // The update check runs before user code, so an app that exits
            // early still gets its notice, and so the per-app state directory
            // is resolved before anything can change the working directory.
            if let Some((const_name, byte_len)) = update_init.as_ref() {
                let blob_ptr = format!("@{}", const_name);
                let len_str = byte_len.to_string();
                blk.call_void(
                    "perry_update_notify_startup",
                    &[(PTR, blob_ptr.as_str()), (I32, len_str.as_str())],
                );
            }
            if let Some((const_name, byte_len)) = text_rule.as_ref() {
                let (texts, len) = (format!("@{const_name}"), byte_len.to_string());
                blk.call_void(
                    "js_text_rule_install",
                    &[(PTR, texts.as_str()), (I64, len.as_str())],
                );
            }
            // i18n: register the configured locale list + resolve the runtime
            // locale BEFORE any module init runs, so module-top-level `t()`
            // calls and format wrappers already see the detected locale.
            if let Some((ptrs_global, lens_global, count, default_idx, currencies)) =
                i18n_startup.as_ref()
            {
                let ptrs_ref = format!("@{}", ptrs_global);
                let lens_ref = format!("@{}", lens_global);
                let count_str = count.to_string();
                let default_str = default_idx.to_string();
                blk.call_void(
                    "perry_i18n_init",
                    &[
                        (PTR, ptrs_ref.as_str()),
                        (PTR, lens_ref.as_str()),
                        (I32, count_str.as_str()),
                        (I32, default_str.as_str()),
                    ],
                );
                if let Some((const_name, byte_len)) = currencies {
                    let pairs_ptr = format!("@{}", const_name);
                    let pairs_len = byte_len.to_string();
                    blk.call_void(
                        "perry_i18n_set_currencies",
                        &[(PTR, pairs_ptr.as_str()), (I32, pairs_len.as_str())],
                    );
                }
            }
            // Wire up stdlib HANDLE_METHOD_DISPATCH eagerly when stdlib is
            // linked, not lazily from `ensure_pump_registered` (first deferred-promise
            // resolution): a sync-only program (e.g. pure crypto/hash pipelines, issue #86) would
            // never register the dispatcher, and handle-based method calls would fall through
            // to `js_native_call_method`, which returns a non-Perry NaN
            // (`typeof === 'number'`). Guarded on `needs_stdlib` because
            // the runtime-only link doesn't pull in the stub symbol.
            if cross_module.needs_stdlib {
                blk.call_void("js_stdlib_init_dispatch", &[]);
            }
            // #10428/#10429: linked providers register their module-export
            // dispatchers before any module init (see `native_provider_installs`).
            for install in &cross_module.app_metadata.native_provider_installs {
                blk.call_void(install, &[]);
            }
            // Start the Geisterhand HTTP inspector if requested. The
            // port comes from `--geisterhand-port` (default 7676). Calling
            // `perry_geisterhand_start` here also pins the geisterhand
            // server module against macOS's lazy-load `-dead_strip`, so
            // the inspector_ui HTML embedded via `include_str!` makes it
            // into the final binary instead of being eliminated as
            // unreferenced rodata.
        }
        if !is_dylib && cross_module.needs_geisterhand {
            // Function was declared above (before `main` claimed
            // `&mut llmod`). Lifetime: `port_str` lives for the body of
            // this block, long enough for `call_void` to consume the
            // `&str` reference.
            let port_str = cross_module.geisterhand_port.to_string();
            let blk = main.block_mut(0).unwrap();
            blk.call_void("perry_geisterhand_start", &[(I32, port_str.as_str())]);
        }
        {
            let blk = main.block_mut(0).unwrap();
            // Entry module's own string pool first.
            blk.call_void(&strings_init_name, &[]);
            // Apply the entry module's top-level `process.env.<NAME> =
            // "<literal>"` assignments NOW — after the string pool is live but
            // BEFORE any dependency's `__init` runs — so eager-inited deps that
            // branch on `process.env` at init time observe what the entry sets,
            // matching Node's require-is-lazy ordering. See
            // `collect_entry_env_literals`. The "NODE_ENV"/"production" string
            // handles are interned here and populated by the strings-init call
            // above (the entry body also references them, so they share slots).
            // Without a dependency only the entry could see it, too early.
            let early = if non_entry_module_prefixes.is_empty() {
                Vec::new()
            } else {
                collect_entry_env_literals(hir)
            };
            for (name, value) in early {
                let name_idx = strings.intern(&name);
                let value_idx = strings.intern(&value);
                let name_global = format!("@{}", strings.entry(name_idx).handle_global);
                let value_global = format!("@{}", strings.entry(value_idx).handle_global);
                let name_box = blk.load(DOUBLE, &name_global);
                let name_bits = blk.bitcast_double_to_i64(&name_box);
                let name_handle = blk.and(I64, &name_bits, crate::nanbox::POINTER_MASK_I64);
                let value_box = blk.load(DOUBLE, &value_global);
                blk.call_void("js_setenv", &[(I64, &name_handle), (DOUBLE, &value_box)]);
            }
            // Then every non-entry module's init in order. Each
            // non-entry module's `<prefix>__init` runs its own string
            // pool init internally before its top-level statements.
            //
            // Issue #753: skip Deferred modules — those reached only
            // through dynamic `import()` edges. Their `<prefix>__init`
            // fires lazily from each `Expr::DynamicImport` dispatch
            // site, idempotently guarded by `@__perry_init_done_<prefix>`
            // so a program that never reaches the dispatch never pays
            // the startup cost. The extern declaration at line ~3947
            // still emits for every non-entry prefix so the dispatch
            // site can resolve the symbol at link time.
            // Seed `globalThis.AsyncLocalStorage` BEFORE any module init:
            // Next.js modules (dist and the bundled app-page runtime alike)
            // snapshot it at module scope, and the eager init order can run
            // those snapshots before node-environment-baseline.js's own
            // assignment — leaving a FakeAsyncLocalStorage that throws
            // Next error E504 on the first request.
            //
            // Emitted ONLY for Next.js-shaped programs: a module of the
            // program lies under `.next/server/**`. Node itself has NO
            // `globalThis.AsyncLocalStorage` — Next's baseline assigns it at
            // runtime — so seeding unconditionally diverges from node for
            // ordinary programs AND installs the async_hooks surface at every
            // program's entry (the native-ABI proof workload's write-barrier
            // budget went 8 → 7921 on exactly that). The path-init list alone
            // is not the test: it also holds every `perry.compilePackages`
            // module, and the auto default compiles every installed package,
            // so any program with an npm dependency would be seeded and build
            // the whole realm at startup.
            if cross_module
                .nextjs_path_init_modules
                .iter()
                .any(|(path, _)| super::is_nextjs_runtime_module(std::path::Path::new(path)))
            {
                blk.call_void("js_globalthis_seed_async_local_storage", &[]);
            }
            // #8040: hand the module table over BEFORE the eager init loop
            // below. It is pure bookkeeping (no init runs here), but a module
            // that performs a runtime path-require DURING its own eager init
            // (Next's webpack-runtime loads chunk 2 while initializing) must
            // already find the compiled chunk. The `<prefix>__init` symbols the
            // rows name are declared above for every non-entry prefix.
            if let Some((table, rows)) = &path_module_table {
                blk.call_void(
                    "js_register_path_module_table",
                    &[
                        (PTR, format!("@{table}").as_str()),
                        (I64, rows.to_string().as_str()),
                    ],
                );
            }
            for (const_name, byte_len, init) in &worker_entry_inits {
                let path_ptr = format!("@{}", const_name);
                let len_str = byte_len.to_string();
                let init_addr = format!("ptrtoint (ptr @{} to i64)", init);
                blk.call_void(
                    "js_worker_threads_register_entry",
                    &[
                        (PTR, path_ptr.as_str()),
                        (I64, len_str.as_str()),
                        (I64, init_addr.as_str()),
                    ],
                );
            }
            // The topo sort intentionally drops cyclic evaluation back-edges.
            // A first eager module can therefore call a later module's hoisted
            // factory without ever reaching that module's __init wrapper. All
            // eager literal pools must be ready before ANY eager body runs.
            // Deferred pools remain lazy and prepare in their own wrapper.
            if main_evaluates_entry {
                blk.store(I8, "1", &format!("@__perry_init_done_{module_prefix}"));
            }
            for prefix in non_entry_module_prefixes {
                if cross_module.deferred_module_prefixes.contains(prefix) {
                    continue;
                }
                let prepare_addr =
                    format!("ptrtoint (ptr @__perry_prepare_literals_{} to i64)", prefix);
                blk.call_void("js_run_module_init_catching", &[(I64, &prepare_addr)]);
            }
            if main_evaluates_entry && ns_populate::before_evaluation(cross_module) {
                let build = ns_populate::builder(hir, cross_module, module_prefix);
                blk.call_void(&build.expect("a namespace built ahead has a builder"), &[]);
            }
            // Image run: the baseline is taken after the runtime prelude and the
            // eager literal pools (strings, function info, ordinary-object shape
            // registrations), right before the first module body, so none of
            // them is program state. Deferred pools prepare in their own wrapper
            // and stay after the baseline.
            // CTEVAL: with `PERRY_CTEVAL_OUT` set at run time the runtime runs
            // the candidate inits and captures their module values, then
            // exits; otherwise it returns at once.
            if cteval {
                blk.call_void(
                    "js_cteval_enter",
                    &[(PTR, &format!("@{}", super::cteval::RUNNER))],
                );
            }
            if snap_image {
                let a = crate::stubs::SNAP_TLS_ANCHORS.map(|n| format!("@{n}"));
                blk.call_void(
                    "js_snap_image_begin",
                    &[(PTR, &a[0]), (PTR, &a[1]), (PTR, &a[2]), (PTR, &a[3])],
                );
            }
            for (index, prefix) in non_entry_module_prefixes.iter().enumerate() {
                if entry_start || cross_module.deferred_module_prefixes.contains(prefix) {
                    continue;
                }
                if let Some(const_name) = debug_init_chain.get(index) {
                    blk.call_void("puts", &[(PTR, &format!("@{}", const_name))]);
                }
                if browser_eval {
                    blk.call(
                        DOUBLE,
                        &format!("{prefix}__eval_v2"),
                        &[(I64, &super::native_browser_entry::undefined_bits())],
                    );
                } else if !cross_module.program_has_tla {
                    blk.call_void(&format!("{}__init", prefix), &[]);
                }
            }
            // SNAP census (`PERRY_SNAP_CENSUS` set while compiling, with
            // `PERRY_GC_INSTRUMENTS=1`): the entry's own body starts here.
            // A program with top-level await evaluates its entry as an async
            // module record; the runtime opens the entry body at that
            // record's body, not here, before any module body has run.
            if main_evaluates_entry
                && !cross_module.program_has_tla
                && std::env::var_os("PERRY_SNAP_CENSUS").is_some_and(|v| !v.is_empty())
            {
                blk.call_void("js_snap_entry_body", &[]);
            }
            if snap_image {
                blk.call_void("js_snap_image_cut", &[]);
            }
        }
        // Mark the boundary between init prelude and user code so
        // hoisted post-init setup (cached `@perry_class_keys_*` loads
        // for the inline allocator) is spliced AFTER the init calls.
        // Without this, the load reads the global before
        // `__perry_init_strings_*` populates it — `keys_array` is null
        // on every freshly allocated object and field-by-name lookup
        // returns undefined.
        main.mark_entry_init_boundary();
        let main_init: &[perry_hir::Stmt] = if entry_in_init { &[] } else { &hir.init };
        let flat_const_ids: std::collections::HashSet<u32> =
            cross_module.flat_const_arrays.keys().copied().collect();
        let (mut main_shadow_slot_map, _) = enable_module_init_shadow_frame(
            &cross_module.closure_writes,
            main,
            main_init,
            &flat_const_ids,
            &cross_module.scope_map,
            browser_eval,
        );
        let browser_this_stack = super::native_browser_entry::receiver_slot(
            main,
            hir,
            main_shadow_slot_map.len() as u32,
        );
        // #10663: module init is the textbook run-once body.
        super::helpers::decide_straight_line_store_outline(main, main_init);

        let main_boxed_vars = module_boxed_vars.clone();
        let clamp_fn_ids: std::collections::HashSet<u32> = cross_module
            .clamp3_functions
            .union(&cross_module.clamp_u8_functions)
            .chain(cross_module.returns_int_functions.iter())
            .copied()
            .collect();
        // `--opt-report` (#6952) attribution scope; no-op when off.
        let _life_scope = crate::collectors::life_census::compiling(None);
        let _opt_report_scope = crate::opt_report::enter_region(
            "module_init",
            crate::opt_report::RegionKind::ModuleInit,
        );
        let main_native_facts = crate::collectors::collect_native_region_fact_graph(
            main_init,
            &[],
            RegionFactInputs {
                flat_const_ids: &flat_const_ids,
                clamp_fn_ids: &clamp_fn_ids,
                arg_dependent_clamp_fn_ids: &cross_module.clamp3_functions,
                boxed_vars: &main_boxed_vars,
                module_globals,
                // Module scope IS this body: its `Stmt::Let`s are walked directly, so
                // there is nothing to seed from an enclosing scope (#6369).
                binding_types: &HashMap::new(),
                classes,
                compile_time_constants: &cross_module.compile_time_constants,
                module_dispatch: &cross_module.module_dispatch,
                // #9363: module-scope views need their construction proofs here
                // too — passing an empty map kept top-level accumulator loops on
                // the rooted/guarded path while in-function ones were clean.
                module_global_proven_types: &cross_module.module_global_proven_types,
                proven_int32: crate::codegen::facts_int32_locals::none(),
            },
        );
        // #9363: the same redundant-shadow-slot pruning `codegen/function.rs`
        // does, which module init never got. The shadow map is built above
        // from the CONSERVATIVE pointer-typed-locals scan, before the fact
        // graph exists; a local the whole-write proof later shows can only
        // hold a Number keeps a root slot it can never need. That slot is not
        // just wasted stores: `local_is_inert_primitive` refuses any local
        // with one, so the accumulator of `sum += buf[i]` was never inert,
        // `loop_may_allocate` stayed true, and the inner loop kept a
        // per-iteration volatile GC poll that blocks vectorization. In a
        // function body the same loop was already clean — this was the whole
        // top-level/in-function asymmetry.
        //
        // `enable_post_init_shadow_frame` sized the frame from the unpruned
        // map, so the retained slot indices stay valid with holes, exactly as
        // in the function-body twin.
        super::helpers::drop_number_local_root_slots(
            &mut main_shadow_slot_map,
            main_native_facts.number_by_construction_locals(),
        );
        let main_shadow_slot_clears_after_stmt =
            crate::collectors::collect_shadow_slot_clear_points(
                main_init,
                &main_shadow_slot_map,
                &cross_module.scope_map,
            );

        // #7109: the program-entry body participates in canonical (i32/u32/Str)
        // selection on exactly the per-value rules a function body uses. There
        // is no structural context reason to deny — see
        // `expr::MODULE_INIT_CONTEXT` for the audit — so the only remaining
        // gates are the two bisection env knobs.
        // #7128: one derivation, each flag reading its own knob. `Entry`
        // pins `allows_ptr_shape` off structurally (see below).
        let repsel_flags = crate::expr::RepselContextFlags::for_entry();
        let repsel_allows = repsel_flags.allows_canonical_i32;
        let repsel_str_allows = repsel_flags.allows_canonical_str;
        // The two value-level screens the `Stmt::Let` site consults (#7106
        // collected them for the report only; now they are load-bearing).
        let repsel_closure_refs = if repsel_allows || repsel_str_allows {
            crate::expr::collect_closure_referenced_locals(main_init)
        } else {
            std::collections::HashSet::new()
        };
        let repsel_str_ineligible = if repsel_str_allows {
            crate::expr::collect_canonical_str_ineligible_locals(main_init)
        } else {
            std::collections::HashSet::new()
        };
        let mut init_local_types: HashMap<u32, perry_hir::types::Type> = HashMap::new();
        crate::boxed_vars::collect_let_types_in_stmts(main_init, &mut init_local_types);
        let mut ctx = FnCtx {
            compound_get: None,
            for_in_facts: Default::default(),
            for_in_snapshots: Default::default(),
            for_in_keys_locals: Default::default(),
            for_in: Default::default(),
            numeric_order_functions: cross_module.numeric_order_functions,
            numeric_order_closures: cross_module.numeric_order_closures,
            initialized_lets: Default::default(),
            program_has_worker: cross_module.program_has_worker,
            program_has_tla: cross_module.program_has_tla,
            program_may_register_loader_hooks: cross_module.program_may_register_loader_hooks,
            performance_now_is_clock: cross_module.performance_now_is_clock,
            process_stdio_unlinked: cross_module.process_stdio_unlinked,
            program_has_thread_agents: cross_module.program_has_thread_agents,
            func: main.owning_js_frame(),
            module_slug: crate::expr::native_region_slug(strings.module_prefix()),
            source_function: "module_init".to_string(),
            source_function_slug: crate::expr::native_region_slug("module_init"),
            active_region_id: None,
            byte_view_fallback_loop: false,
            native_facts: &main_native_facts,
            locals: HashMap::new(),
            local_types: init_local_types,
            proven_local_types: HashMap::new(),
            typed_locals: std::collections::HashMap::new(),
            code_unit_locals: std::collections::HashSet::new(),
            confined_arrays: &cross_module.definite_init.confined,
            var_proof_scopes: &cross_module.var_proof_scopes,
            confined_array_read: false,
            guarded_discriminant_aliases: HashMap::new(),
            module_global_proven_types: &cross_module.module_global_proven_types,
            module_global_transfers: &cross_module.module_global_transfers,
            reassigned_locals: crate::collectors::reassigned_locals_and_globals(
                main_init,
                cross_module
                    .module_dispatch
                    .globals_written_by_functions(module_globals),
            ),
            index_alias_writers: crate::collectors::spec_abi_sites::index_alias_writers(
                main_init,
                &[],
                cross_module
                    .module_dispatch
                    .globals_written_by_functions(module_globals),
            ),
            const_string_locals: HashMap::new(),
            const_number_locals: HashMap::new(),
            current_block: 0,
            discard_expr_value: false,
            discard_this_expr: false,
            snap_lowering: Default::default(),
            literal_chunk_fill: false,
            truthy_call_result_requested: false,
            pending_truthy_call_result: None,
            func_names,
            strings,
            loop_targets: Vec::new(),
            label_targets: HashMap::new(),
            pending_labels: Vec::new(),
            region_only_label: None,
            classes,
            class_hierarchy: &cross_module.class_hierarchy,
            wpfacts: cross_module.wpfacts.clone(),
            program_layouts: cross_module.program_layouts.clone(),
            receiver_families: cross_module.receiver_families.clone(),
            wpfacts_sites: 0,
            wpfacts_tested: Vec::new(),
            wpfacts_off: false,
            rest_b1: None,
            rest_counter: Vec::new(),
            inline_new_leaf: Vec::new(),
            ctor_receiver: None,
            ctor_receiver_selector: None,
            wpfacts_this: Vec::new(),
            this_stack: browser_this_stack,
            super_called_stack: Vec::new(),
            shared_super_scope_active: false,
            lexical_this_uses_derived_binding: None,
            inline_ctor_return: Vec::new(),
            recv_run: None,
            recv_run_store_member: false,
            this_run: Default::default(),
            new_target_stack: Vec::new(),
            class_stack: Vec::new(),
            in_static_member: false,
            method_home_local: None,
            methods,
            module_globals,
            import_function_prefixes,
            import_function_origin_names: &cross_module.import_function_origin_names,
            import_function_v8_specifiers: &cross_module.import_function_v8_specifiers,
            // Issue #841: node:submodule named-import + namespace registries.
            import_function_node_submodule: &cross_module.import_function_node_submodule,
            namespace_node_submodules: &cross_module.namespace_node_submodules,
            namespace_v8_specifiers: &cross_module.namespace_v8_specifiers,
            closure_captures: Default::default(),
            current_closure_ptr: None,
            current_closure_slot: None,
            step_cells: None,
            enums,
            is_async_fn: false,
            // #9423: an ESM is strict code (ES2024 SS11.2.2) and so is a Script
            // with a `"use strict"` prologue. This was hardcoded `false`, so
            // every codegen lane keyed on the CONTEXT rather than on a
            // node-carried flag ran module top-level code sloppy.
            is_strict_fn: hir.init_is_strict,
            static_field_globals,
            class_ids,
            class_keys_globals: &cross_module.class_keys_globals,
            class_field_counts: &cross_module.class_field_counts,
            anon_key_adds: &cross_module.anon_key_adds,
            class_init_chains: &cross_module.class_init_chains,
            class_header_image_globals: &cross_module.class_header_images,
            class_birth_reps: &cross_module.class_birth_reps,
            imported_class_ctors: &cross_module.imported_class_ctors,
            func_signatures,
            func_synthetic_arguments,
            func_returns_class: &cross_module.func_returns_class,
            boxed_vars: main_boxed_vars,
            prealloc_boxes: std::collections::HashSet::new(),
            tdz_boxes: std::collections::HashSet::new(),
            compiler_private_async_i32_control_locals: &cross_module
                .compiler_private_async_i32_control_locals,
            compiler_private_async_i1_control_locals: &cross_module
                .compiler_private_async_i1_control_locals,
            scope_map: &cross_module.scope_map,
            string_accumulator_locals: &cross_module.string_accumulator_locals,
            contents_stable_bindings: &cross_module.contents_stable_bindings,
            option_stable_bindings: &cross_module.option_stable_bindings,
            loop_pushed_arrays: &cross_module.loop_pushed_arrays,
            pushed_array_birth: 0,
            non_escaping_read_of: None,
            non_escaping_import: None,
            closure_rest_params,
            local_closure_func_ids: HashMap::new(),
            immutable_closure_bindings: None,
            local_closure_param_counts: HashMap::new(),
            resolved_plain_callback_targets: HashMap::new(),
            entry_callee_slots: HashMap::new(),
            resolved_versioned_loop_callback_targets: HashMap::new(),
            trusted_box_captures: false,
            fixed_generator_state: false,
            private_resume_frame: false,
            private_async_resume_frame: false,
            resume_locals: None,
            versioned_loop_deopt_context: None,
            trusted_box_capture_ptrs: HashMap::new(),
            scope_capture_bases: HashMap::new(),
            ready_cell_roots: Default::default(),
            local_func_ref_ids: HashMap::new(),
            option_object_locals: HashMap::new(),
            object_literal_locals: HashSet::new(),
            constructed_kind_locals: HashMap::new(),
            namespace_imports: &cross_module.namespace_imports,
            namespace_source_prefixes: &cross_module.namespace_source_prefixes,
            deferred_namespace_imports: &cross_module.deferred_namespace_imports,
            namespace_member_prefixes: &cross_module.namespace_member_prefixes,
            namespace_member_nested: &cross_module.namespace_member_nested,
            cjs_interop_namespaces: &cross_module.cjs_interop_namespaces,
            namespace_member_origin_names: &cross_module.namespace_member_origin_names,
            local_async_funcs: &cross_module.local_async_funcs,
            local_generator_funcs: &cross_module.local_generator_funcs,
            fixed_generator_funcs: &cross_module.fixed_generator_funcs,
            async_step_closures: &cross_module.async_step_closures,
            funcs_reading_dynamic_this: &cross_module.funcs_reading_dynamic_this,
            funcs_counting_arguments: &cross_module.funcs_counting_arguments,
            type_aliases: &cross_module.type_aliases,
            imported_func_param_counts: &cross_module.imported_func_param_counts,
            imported_func_has_rest: &cross_module.imported_func_has_rest,
            imported_func_synthetic_arguments: &cross_module.imported_func_synthetic_arguments,
            imported_func_rest_and_arguments: &cross_module.imported_func_rest_and_arguments,
            imported_func_receivers: &cross_module.imported_func_receivers,
            method_param_counts: &cross_module.method_param_counts,
            method_has_rest: &cross_module.method_has_rest,
            method_has_synthetic_arguments: &cross_module.method_has_synthetic_arguments,
            method_arguments_length_only: &cross_module.method_arguments_length_only,
            imported_func_return_types: &cross_module.imported_func_return_types,
            ffi_signatures: &cross_module.ffi_signatures,
            ffi_aliases: &cross_module.ffi_aliases,
            imported_class_sources: &cross_module.imported_class_sources,
            imported_class_original_names: &cross_module.imported_class_original_names,
            interfaces: &cross_module.interfaces,
            try_depth: 0,
            derived_super_closes: Vec::new(),
            pending_declares: Vec::new(),
            pending_helpers: Vec::new(),
            array_record_length_local: None,
            array_stack_records: Default::default(),
            collection_loop: None,
            integer_locals: main_native_facts.integer_locals(),
            int_valued_i64_locals: main_native_facts.int_valued_i64_locals(),
            not_bigint_locals: main_native_facts.not_bigint_locals(),
            number_by_construction_locals: main_native_facts.number_by_construction_locals(),
            facts_number_locals: crate::codegen::facts_number_locals::none(),
            facts_number_cells: crate::codegen::facts_number_locals::none(),
            facts_int32_locals: crate::codegen::facts_int32_locals::none(),
            unsigned_i32_locals: main_native_facts.unsigned_i32_locals(),
            shadow_slots_bound: main_shadow_slot_map.values().copied().collect(),
            temp_roots: crate::rooting::TempRootPool::default(),
            scoped_temp_roots: Vec::new(),
            shadow_slot_map: main_shadow_slot_map,
            persistent_shadow_slots: std::collections::HashSet::new(),
            declared_only_numeric_locals: std::collections::HashSet::new(),
            shadow_slot_clears_after_stmt: main_shadow_slot_clears_after_stmt,
            arena_state_slot: None,
            arena_state_lazy: false,
            agent_block: None,
            class_keys_slots: HashMap::new(),
            class_shape_slots: HashMap::new(),
            class_header_images: HashMap::new(),
            array_length_snapshots: HashMap::new(),
            string_window_array_facts: Vec::new(),
            suppressed_cleared_shadow_slots: std::collections::HashSet::new(),
            region_loops: Vec::new(),
            region_loop_facts: Vec::new(),
            element_shape_loop_facts: Vec::new(),
            i32_counter_slots: HashMap::new(),
            record_packed_admissions: std::collections::HashMap::new(),
            numeric_accumulator_f64_slots: HashMap::new(),
            receiver_descriptors: Default::default(),
            fn_base: Default::default(),
            held_lens: Vec::new(),
            loop_polls: Default::default(),
            poll_stride_counter_slot: None,
            poll_reenter: None,
            nopoll_clone_depth: 0,
            leaf_checked_copy_depth: 0,
            nopoll_typed: Default::default(),
            branch_test: None,
            nopoll_stride: None,
            nopoll_private: None,
            nopoll_resumed_init: None,
            ta_held: Default::default(),
            ta_resolves: Default::default(),
            ta_hold_regions: Vec::new(),
            ta_int_cmp_off: false,
            nopoll_live: Default::default(),
            nopoll_region_sites: Default::default(),
            call_free_tier_loops: 0,
            deferred_integer_update_accumulators: HashSet::new(),
            i64_local_slots: std::collections::HashMap::new(),
            u8_lane_locals: std::collections::HashMap::new(),
            iom: Default::default(),
            u8_lane_let: None,
            u8_miss_arm: None,
            exact_lane_locals: std::collections::HashMap::new(),
            local_slot_reps: HashMap::new(),
            // #7109: this entry body selects canonical i32/u32/Str on the same
            // per-value rules as a function body. Phase 1 (#6903) excluded it
            // on the premise that "the win lives in function bodies"; 9 of the
            // 17 suite benchmarks put their entire hot loop at module top
            // level, so it does not. `expr::MODULE_INIT_CONTEXT` carries the
            // audit of every entry-body property that made the exclusion look
            // load-bearing.
            repsel_context_allows_canonical_i32: repsel_allows,
            repsel_context_denial: None,
            // Ptr<Shape> stays off here, on its own flag now: Phase 5a reused
            // the canonical-i32 gate, and #6991 is a live rooting bug for a
            // compiled receiver held across the globalThis-population
            // collection — which runs around module init.
            repsel_context_allows_ptr_shape: repsel_flags.allows_ptr_shape,
            repsel_ptr_shape_context_denial: repsel_flags.ptr_shape_denial,
            repsel_closure_ref_locals: repsel_closure_refs,
            repsel_context_allows_canonical_str: repsel_str_allows,
            repsel_str_ineligible_locals: repsel_str_ineligible,
            spec_abi_functions: &cross_module.spec_abi_functions,
            spec_return_proofs: &cross_module.spec_return_proofs,
            spec_ta_bindings: &cross_module.spec_ta_bindings,
            spec_ta_ready: std::collections::HashSet::new(),
            spec_i32_params: std::collections::HashSet::new(),
            spec_bool_params: std::collections::HashSet::new(),
            sig_return: None,
            sig_return_zero_tol: false,
            sig_record_return: None,
            typed_methods: &cross_module.typed_methods,
            typed_element_locals: std::collections::HashSet::new(),
            create_families: Default::default(),
            map_kind_arm: false,
            class_guard_window: None,
            map_entry_fusion: Default::default(),
            i1_local_slots: HashMap::new(),
            index_used_locals: main_native_facts.index_used_locals(),
            strictly_i32_bounded_locals: main_native_facts.strictly_i32_bounded_locals(),
            i18n: &cross_module.i18n,
            dynamic_import_path_to_prefix: &cross_module.dynamic_import_path_to_prefix,
            local_class_aliases: HashMap::new(),
            local_class_field_aliases: HashMap::new(),
            local_id_to_name: HashMap::new(),
            local_value_aliases: HashMap::new(),
            local_imported_object_aliases: HashMap::new(),
            imported_vars: &cross_module.imported_vars,
            imported_object_literals: &cross_module.imported_object_literals,
            object_literal_method_candidates: &cross_module.object_literal_method_candidates,
            compile_time_constants: main_native_facts.compile_time_constants(),
            target_triple: &cross_module.target_triple,
            app_metadata: &cross_module.app_metadata,
            scalar_replaced: std::collections::HashMap::new(),
            pod_records: std::collections::HashMap::new(),
            pod_views: std::collections::HashMap::new(),
            scalar_replaced_arrays: std::collections::HashMap::new(),
            scalar_replaced_split_part_lengths: std::collections::HashMap::new(),
            scalar_replaced_uppercase_sources: std::collections::HashMap::new(),
            scalar_slot_shadow_slots: std::collections::HashMap::new(),
            scalar_ctor_target: Vec::new(),
            non_escaping_news: main_native_facts.non_escaping_news().clone(),
            life_claims: main_native_facts.life_claims(),
            non_escaping_new_used_fields: main_native_facts.non_escaping_new_used_fields().clone(),
            non_escaping_arrays: main_native_facts.non_escaping_arrays().clone(),
            non_escaping_array_used_indices: main_native_facts
                .non_escaping_array_used_indices()
                .clone(),
            non_escaping_array_length_only_indices: main_native_facts
                .non_escaping_array_length_only_indices()
                .clone(),
            fusible_uppercase_locals: main_native_facts.fusible_uppercase_locals().clone(),
            suffix_cursor_locals: main_native_facts.suffix_cursor_locals().clone(),
            suffix_cursors: std::collections::HashMap::new(),
            utf16_cursors: std::collections::HashMap::new(),
            non_escaping_object_literals: main_native_facts.non_escaping_object_literals().clone(),
            non_escaping_object_literal_used_fields: main_native_facts
                .non_escaping_object_literal_used_fields()
                .clone(),
            flat_const_arrays: &cross_module.flat_const_arrays,
            array_row_aliases: HashMap::new(),
            clamp3_functions: &cross_module.clamp3_functions,
            clamp_u8_functions: &cross_module.clamp_u8_functions,
            integer_returning_functions: &cross_module.returns_int_functions,
            i32_identity_functions: &cross_module.i32_identity_functions,
            param_int_ranges: &cross_module.param_int_ranges,
            typed_f64_functions: &cross_module.typed_f64_functions,
            typed_i32_functions: &cross_module.typed_i32_functions,
            typed_string_functions: &cross_module.typed_string_functions,
            typed_i1_functions: &cross_module.typed_i1_functions,
            typed_i1_function_param_reps: &cross_module.typed_i1_function_param_reps,
            typed_f64_methods: &cross_module.typed_f64_methods,
            pshape_methods: &cross_module.pshape_methods,
            pshape_arg_methods: &cross_module.pshape_arg_methods,
            nonnegative_index_methods: &cross_module.nonnegative_index_methods,
            trusted_array_param_handles: HashMap::new(),
            versioned_indexed_loop_facts: Vec::new(),
            in_rare_loop_copy: false,
            stable_packed_loop_facts: Vec::new(),
            pshape_tower_routable: &cross_module.pshape_tower_routable,
            proven_this: None,
            guarded_this_class: None,
            proven_shape_params: std::collections::HashMap::new(),
            typed_i32_methods: &cross_module.typed_i32_methods,
            typed_f64_receiver_methods: &cross_module.typed_f64_receiver_methods,
            typed_i1_methods: &cross_module.typed_i1_methods,
            typed_string_methods: &cross_module.typed_string_methods,
            typed_i1_method_param_reps: &cross_module.typed_i1_method_param_reps,
            typed_f64_closures: &cross_module.typed_f64_closures,
            env_free_closures: &cross_module.env_free_closures,
            closure_object_unread: false,
            closure_signatures: &cross_module.closure_signatures,
            typed_i32_closures: &cross_module.typed_i32_closures,
            typed_i1_closures: &cross_module.typed_i1_closures,
            typed_i1_closure_param_reps: &cross_module.typed_i1_closure_param_reps,
            typed_string_closures: &cross_module.typed_string_closures,
            typed_closure_capture_reps: &cross_module.typed_closure_capture_reps,
            was_unrolled: hir.init_was_unrolled,
            birth_table_counter: birth_table_base,
            ic_globals: Vec::new(),
            born_let: None,
            typed_parse_rodata: Vec::new(),
            buffer_data_slots: HashMap::new(),
            native_arena_owner_aliases: HashMap::new(),
            native_arena_ambiguous_owner_aliases: HashSet::new(),
            disable_buffer_fast_path: cross_module.disable_buffer_fast_path,
            module_has_shape_barrier_sites: cross_module.module_dispatch.has_shape_barrier_sites(),
            min_length_bounds: HashMap::new(),
            bounded_buffer_index_pairs: Vec::new(),
            guarded_buffer_index_pairs: Vec::new(),
            buffer_hazard_reasons: HashMap::new(),
            native_i32_aliases: HashMap::new(),
            int_range_aliases: HashMap::new(),
            int32_shadow_plan: std::collections::HashSet::new(),
            int32_shadows: std::collections::HashMap::new(),
            number_shadow_plan: std::collections::HashSet::new(),
            number_shadows: std::collections::HashMap::new(),
            int_twins: Default::default(),
            var_heads: Default::default(),
            int_range_facts: Vec::new(),
            next_loop_proof_scope_id: 0,
            nonnegative_integer_locals: HashSet::new(),
            nonnegative_integer_starts: HashSet::new(),
            elided_arguments: HashMap::new(),
            native_rep_records: Vec::new(),
            known_noalias_buffer_locals: main_native_facts.known_noalias_buffer_locals(),
            sealed_buffer_locals: main_native_facts.sealed_buffer_locals(),
            late_exposed_buffer_locals: main_native_facts.late_exposed_buffer_locals(),
            buffer_alias_scopes,
        };
        if entry_in_init {
            // SNAP census: the entry module's evaluation is the entry body. A
            // direct body is no such evaluation: `js_snap_entry_body` opened it.
            if !main_evaluates_entry
                && std::env::var_os("PERRY_SNAP_CENSUS").is_some_and(|v| !v.is_empty())
            {
                let worker = if cross_module.program_has_worker {
                    "1"
                } else {
                    "0"
                };
                ctx.block()
                    .call_void("js_snap_entry_module", &[(I32, worker)]);
            }
            let esm = entry_evaluates_as_esm(hir, cross_module);
            let esm_arg = if esm { "1" } else { "0" };
            if trapped_entry {
                let evaluate =
                    format!("ptrtoint (ptr @{} to i64)", entry_start_name(module_prefix));
                ctx.block()
                    .call_void("js_run_entry", &[(I64, &evaluate), (I32, esm_arg)]);
            } else if cross_module.program_has_tla {
                if esm {
                    ctx.block().call_void("js_mark_entry_module_esm", &[]);
                }
                let record =
                    ctx.block()
                        .call(I64, &format!("{}__async_record", module_prefix), &[]);
                // A library has no loop that runs the jobs of a report.
                if (esm && !is_dylib) || cross_module.app_metadata.may_take_uncaught {
                    ctx.block().call_void(
                        "js_async_module_entry_reporting",
                        &[(I64, &record), (I32, esm_arg)],
                    );
                } else {
                    ctx.block()
                        .call_void("js_async_module_entry", &[(I64, &record)]);
                }
            } else if direct_body {
                ctx.block()
                    .call_void(&format!("{module_prefix}__init_body"), &[]);
            } else {
                ctx.block().call_void(&entry_start_name(module_prefix), &[]);
            }
        } else {
            // ESM entry (import/export syntax or top-level await — Node's module
            // detection): mark the pending module-evaluation checkpoint so the
            // first microtask drain finishes promise/queueMicrotask jobs before
            // the nextTick queue, matching Node's job-within-checkpoint ordering
            // for ESM evaluation (#788). CJS-style entries keep ticks-first.
            //
            // #9412: "has imports or exports" is not the same question for a
            // CommonJS entry, because `cjs_wrap` gives every CommonJS file BOTH —
            // a synthetic `import { createRequire as __perry_cjs_create_require }
            // from 'node:module'` and an `export default _cjs`. So any entry
            // containing a bare `require(` answered "ESM" here and ran its
            // `process.nextTick` callbacks AFTER the promise queue, where Node
            // runs a CommonJS program's ticks first. Measured against Node 26:
            // an entry as `.cjs` prints ["tick","promise","await"], the same file
            // as `.mjs` prints ["promise","await","tick"] — the deferral is right,
            // it was just being applied to the wrong module kind. Every real
            // bundle requires a builtin and every minimal fixture doesn't, so the
            // ordering was correct in exactly the programs a test suite contains.
            //
            // Only this checkpoint is re-gated. `is_esm_entry` below keeps its
            // original meaning for GlobalDeclarationInstantiation: a CommonJS
            // module's top-level `function` declarations live inside the module
            // wrapper and are NOT global-object properties either, so "not a
            // Script" is the right answer there for a wrapped entry too — and
            // that predicate is mirrored in `perry-hir`'s `lower_module_fn`,
            // which runs before the wrap flag is knowable here.
            if entry_evaluates_as_esm(hir, cross_module) {
                ctx.block().call_void("js_mark_entry_module_esm", &[]);
            }
            // Initialize static class fields with their declared init
            // expressions. Runs once at the top of main, before user code.
            //
            // Split into two phases (#894): early emits the bits that don't
            // read user-let values (Error-extending class registry, well-
            // known symbol method hooks); late runs AFTER user init so
            // computed-Symbol-key static fields whose key/init reference
            // module-level lets see populated slots.
            init_static_fields_early(&mut ctx, hir)?;
            // #5579: GlobalDeclarationInstantiation for a Script. A non-ESM entry
            // program runs as a *Script*, so its bare top-level `function`
            // declarations become own properties of the global object (observable
            // via `Object.prototype.hasOwnProperty.call(globalThis, name)` — the
            // check the Test262 async harness uses for `$DONE`). ESM modules
            // (import/export syntax or top-level await) instead bind in the
            // module record and do NOT reflect. #11591: HIR only fills these lists
            // under the global-script opt-in (`PERRY_GLOBAL_SCRIPT_THIS`); a `.ts`
            // entry is a module under Node, so by default both are empty.
            //
            // Gated additionally on the program actually referencing `globalThis`:
            // if it never reads the global object the reflection is unobservable,
            // so skipping it avoids adding dynamic-property-helper calls (and their
            // startup cost) to every pure program's module init. Emitted before
            // user init so the functions are visible to top-level code (hoisting).
            let is_esm_entry =
                !hir.imports.is_empty() || !hir.exports.is_empty() || hir.has_top_level_await;
            if !is_esm_entry && hir.references_global_this {
                emit_script_global_function_decls(&mut ctx, hir);
            }
            if !is_esm_entry {
                emit_annexb_global_undefined_decls(&mut ctx, hir);
            }
            // A module that namespace-imports ITSELF is its own namespace
            // consumer: its namespace object must exist before the body runs,
            // because the body may hand the whole namespace to a function that
            // enumerates it (trails' activesupport does this through
            // `include()`). Populating at the tail left that read seeing the
            // global's initial NaN-boxed `undefined`.
            let built_ahead = ns_populate::before_evaluation(cross_module);
            if built_ahead {
                ns_populate::define(
                    &mut ctx,
                    hir,
                    cross_module,
                    namespace_key_globals,
                    module_prefix,
                    permanent_image,
                );
            }
            let self_namespace_populated = cross_module.namespace_self_import
                && !built_ahead
                && (!cross_module.namespace_entries.is_empty()
                    || cross_module.is_dynamic_import_target)
                && !ctx.block().is_terminated();
            if self_namespace_populated {
                emit_namespace_populator(
                    &mut ctx,
                    &cross_module.namespace_entries,
                    namespace_key_globals,
                    module_prefix,
                    permanent_image,
                    cross_module.namespace_adopts_cjs_exports,
                );
            }
            crate::expr::agent_ptr::begin_activation(&mut ctx);
            let _once = crate::verify_facts::run_once(ctx.func);
            stmt::lower_top_level_stmts(&mut ctx, main_init)
                .with_context(|| format!("lowering init statements of module '{}'", hir.name))?;
            debug_assert_eq!(
                ctx.leaf_checked_copy_depth, 0,
                "a checked loop copy was left open"
            );
            crate::expr::agent_ptr::finish_activation(&mut ctx);

            // Issue #100: populate `@__perry_ns_<module_prefix>` from the
            // namespace_entries list AFTER user init has run (so every
            // local export's binding is set) and BEFORE the event-loop
            // bootstrap (so the namespace is observable to any consumer
            // who dispatches `await import("./this_module.ts")` during
            // event-loop turns). For the entry-module case this is the
            // unusual scenario where some other module dynamic-imports
            // the entry itself — uncommon but supported.
            // Issue #842: also run the populator for side-effect-only
            // dynamic-import targets (`namespace_entries` empty but module
            // is a target). The populator emits `js_create_namespace(0, ...)`
            // → an empty NaN-boxed object → stored into `@__perry_ns_<prefix>`,
            // satisfying the consumer-side extern reference.
            if !self_namespace_populated
                && !built_ahead
                && (!cross_module.namespace_entries.is_empty()
                    || cross_module.is_dynamic_import_target)
                && !ctx.block().is_terminated()
            {
                emit_namespace_populator(
                    &mut ctx,
                    &cross_module.namespace_entries,
                    namespace_key_globals,
                    module_prefix,
                    permanent_image,
                    cross_module.namespace_adopts_cjs_exports,
                );
            }
        }

        if !ctx.block().is_terminated() {
            if main_evaluates_entry {
                ctx.block()
                    .store(I8, "2", &format!("@__perry_init_done_{module_prefix}"));
            }
            if browser_eval {
                ctx.block()
                    .ret(DOUBLE, &super::native_browser_entry::undefined());
            } else if is_dylib {
                // Dylib: no event loop — the host manages its own event
                // loop and calls perry_fn_* entry points as needed. Just
                // return after running top-level statements (which set up
                // module-level state like Maps, class registrations, etc.).
                ctx.block().ret_void();
            } else if cross_module.program_is_synchronous && !trapped_entry {
                // Proven synchronous program (see perry's `sync_program`):
                // nothing can be queued, so there is no loop to drain and no
                // `beforeExit` to emit — only Node's exit sequence. Skipping
                // the loop drops the microtask runner and the event-loop
                // phases from the link. An error of a trapped entry is reported
                // by a queued job, so that entry keeps the loop.
                crate::verify_facts::life_measure::turn(&mut ctx);
                ctx.block().call_void("js_process_run_exit_sequence", &[]);
                ctx.block()
                    .call_void("js_process_run_finalization_exit", &[]);
                ctx.block().call_void(
                    "js_gc_release_current_thread_collection_side_allocations",
                    &[],
                );
                let final_exit_code = ctx.block().call(I32, "js_process_pending_exit_code", &[]);
                ctx.block().ret(I32, &final_exit_code);
            } else {
                // Event loop: keep running while there are active event
                // sources (timers, intervals, WS servers, pending stdlib
                // async ops). Without this, event-driven servers (WS,
                // setInterval-based) exit immediately after init.
                //
                // Structure:
                //   loop_header: check if any source is active → body or exit
                //   loop_body:   tick all queues, sleep 10ms, jump to header
                //   loop_exit:   ret 0
                let header_idx = ctx.new_block("event_loop.header");
                let pending_idx = ctx.new_block("event_loop.check_pending");
                let host_ret_idx = ctx.new_block("event_loop.host_return");
                let body_idx = ctx.new_block("event_loop.body");
                // #9441: the post-body liveness re-check and the park it
                // guards. See the comment on `body_check` below.
                let body_check_idx = ctx.new_block("event_loop.body_check");
                let exit_idx = ctx.new_block("event_loop.exit");
                let finalize_idx = ctx.new_block("event_loop.finalize");
                let header_label = ctx.block_label(header_idx);
                let pending_label = ctx.block_label(pending_idx);
                let host_ret_label = ctx.block_label(host_ret_idx);
                let body_label = ctx.block_label(body_idx);
                let body_check_label = ctx.block_label(body_check_idx);
                let exit_label = ctx.block_label(exit_idx);
                let finalize_label = ctx.block_label(finalize_idx);

                // Initial event-loop flush (4 rounds) before entering the
                // main loop — handles fire-and-forget .then() chains that
                // don't need the full event loop. The event-loop microtask
                // entry drains the three timer queues after its promise jobs;
                // do not tick those queues a second time here. Apart from the
                // wasted queue scans, a second tick can run a zero-delay timer
                // scheduled by another timer in the same turn.
                //
                // #6077: `js_promise_run_microtasks_event_loop` is
                // `js_promise_run_microtasks` plus the unhandled-rejection
                // checkpoint (Node's `processPromiseRejections`), which runs
                // between the microtask drain and the timer queues. Only the
                // codegen event loop may use it: this is the one pump whose
                // caller has a fully unwound JS stack, so "no handler yet" here
                // really means "no handler this turn" — the runtime's busy-wait
                // pumps (`for await` over a stream, fs.cp) drain microtasks with
                // a suspended JS frame on the stack and must NOT report.
                for _ in 0..4 {
                    let _ = ctx
                        .block()
                        .call(I32, "js_promise_run_microtasks_event_loop", &[]);
                    crate::verify_facts::life_measure::turn(&mut ctx);
                }
                ctx.block().call_void("js_run_stdlib_pump", &[]);
                ctx.block().br(&header_label);

                // loop_header: host-driven shells (watchOS SwiftUI tree
                // renderer) flag the loop via js_set_event_loop_host_driven
                // from perry_ui_app_run: the shell owns the run loop and
                // ticks timers itself, so the entry must return (Swift calls
                // it as perry_main_init and renders only after it comes back)
                // even while timers are live. Return PLAINLY — the process is
                // not exiting, so the drained-exit epilogue below (beforeExit,
                // exit finalization, unhandled-rejection reporting) must not
                // run at what is effectively app launch.
                ctx.current_block = header_idx;
                let zero = "0".to_string();
                let host_driven = ctx.block().call(I32, "js_event_loop_host_driven", &[]);
                let host_cmp = ctx.block().icmp_ne(I32, &host_driven, &zero);
                ctx.block()
                    .cond_br(&host_cmp, &host_ret_label, &pending_label);

                // host_return: hand control back to the host shell without
                // the drained-exit epilogue.
                ctx.current_block = host_ret_idx;
                ctx.block().ret(I32, "0");

                // check_pending: is there any reason to keep running?
                ctx.current_block = pending_idx;
                let any = emit_event_loop_liveness(&mut ctx, cross_module.needs_stdlib);
                let cmp = ctx.block().icmp_ne(I32, &any, &zero);
                ctx.block().cond_br(&cmp, &body_label, &exit_label);

                // loop_body: both halves of a turn are runtime functions, shared
                // with the loop of a top-level await.
                ctx.current_block = body_idx;
                ctx.block().call_void("js_event_loop_due_phases", &[]);
                crate::verify_facts::life_measure::turn(&mut ctx);
                if cross_module.needs_stdlib {
                    let _ = ctx.block().call(I32, "js_cron_timer_tick", &[]);
                }
                ctx.block().br(&body_check_label);

                // #9441 — body_check: ask the liveness question AGAIN before
                // the poll parks for up to a second. This very turn may have
                // consumed the last event source, and no wake would come. Asked
                // here and not in the runtime, the question is EXACT:
                // `has_cron` is a stdlib symbol the runtime cannot call, so a
                // runtime-side predicate would omit cron and spin on a
                // cron-only program instead of parking.
                ctx.current_block = body_check_idx;
                let still_live = emit_event_loop_liveness(&mut ctx, cross_module.needs_stdlib);
                ctx.block()
                    .call_void("js_event_loop_poll_phases", &[(I32, &still_live)]);
                ctx.block().br(&header_label);

                // loop_exit: fire beforeExit with the would-be exit code,
                // then finish its ticks/promises without consuming timers or
                // I/O completions. If it scheduled another event-loop turn,
                // return to the loop; its next drain emits beforeExit again.
                // Microtasks alone finish here and do not resurrect the loop.
                //
                // `beforeExit` is emitted with the PENDING `process.exitCode`
                // rather than a literal `0`: Node passes the code the process
                // is about to leave with, so `process.exitCode = 5` makes a
                // `beforeExit` listener see `5` (#9403). The *process* status
                // likewise consults `process.exitCode` at the `ret` below
                // (#6666).
                //
                // #9403: then run Node's exit sequence — emit `exit` with that
                // same code. This is the natural-drain arm; `process.exit(N)`
                // and the fatal uncaught-exception / unhandled-rejection paths
                // run the identical sequence from the runtime, and the emit is
                // one-shot so no path can double-fire it. Async work an `exit`
                // listener schedules must not run, and does not: nothing below
                // ticks the timer queues again.
                ctx.current_block = exit_idx;
                ctx.block()
                    .call_void("js_process_emit_before_exit_pending", &[]);
                let _ = ctx
                    .block()
                    .call(I32, "js_promise_run_before_exit_checkpoint", &[]);
                let resumed = emit_event_loop_liveness(&mut ctx, cross_module.needs_stdlib);
                let resumed_cmp = ctx.block().icmp_ne(I32, &resumed, &zero);
                ctx.block()
                    .cond_br(&resumed_cmp, &header_label, &finalize_label);

                ctx.current_block = finalize_idx;
                ctx.block().call_void("js_process_run_exit_sequence", &[]);
                ctx.block()
                    .call_void("js_process_run_finalization_exit", &[]);
                // The one piece of async work Node DOES honour here: V8 runs a
                // microtask checkpoint once `emit("exit")` returns to the top
                // level, so a `.then` queued by an `exit` listener runs (after
                // every listener) on this path — and only on this path, since
                // `process.exit()` leaves without one. Promise jobs only: the
                // nextTick queue and the timer queues stay dark, exactly as in
                // Node.
                let _ = ctx.block().call(I32, "js_promise_run_promise_jobs", &[]);
                ctx.block().call_void("js_trace_events_flush_output", &[]);
                // After the event loop drains, surface any still-unhandled
                // promise rejection (Node exits non-zero; this matches the
                // oracle for `Promise.reject`/combinator-reject programs).
                ctx.block()
                    .call_void("js_promise_report_unhandled_rejections", &[]);
                // The Unix main thread is not guaranteed to run Rust TLS
                // destructors. Release registry-owned collection buffers at
                // the real process-exit boundary, after all exit callbacks.
                ctx.block().call_void(
                    "js_gc_release_current_thread_collection_side_allocations",
                    &[],
                );
                // #6666: natural exit (event loop drained / main returned with
                // no explicit `process.exit()`) returns the stored
                // `process.exitCode` (default 0), matching Node. An uncaught
                // throw (exits 1 via `js_throw`) or an unhandled rejection
                // (exits 1 via `js_promise_report_unhandled_rejections` above)
                // has already terminated the process before reaching here, so
                // those keep their own status and never fall through to this.
                let final_exit_code = ctx.block().call(I32, "js_process_pending_exit_code", &[]);
                ctx.block().ret(I32, &final_exit_code);
            }
        }
        let ic_globals = std::mem::take(&mut ctx.ic_globals);
        let typed_parse_rodata = std::mem::take(&mut ctx.typed_parse_rodata);
        let birth_table_end = ctx.birth_table_counter;
        let pending = std::mem::take(&mut ctx.pending_declares);
        let helpers = std::mem::take(&mut ctx.pending_helpers);
        let buffer_alias_scopes = std::mem::take(&mut ctx.buffer_alias_scopes);
        let native_rep_records = std::mem::take(&mut ctx.native_rep_records);
        drop(ctx);
        llmod.birth_table_counter = birth_table_end;
        llmod.commit_buffer_alias_scopes(buffer_alias_scopes);
        llmod.publish_native_rep_records(native_rep_records);
        for helper in helpers {
            llmod.add_outlined_helper(helper);
        }
        for (name, ret, params) in pending {
            llmod.declare_function(&name, ret, &params);
        }
        for ic_name in &ic_globals {
            llmod.add_site_global(crate::expr::inline_cache_global_definition(ic_name));
        }
        for raw in &typed_parse_rodata {
            llmod.add_site_global(raw.clone());
        }
        // Plugin ABI shim — emitted once, from the dylib/staticlib's entry
        // module (this is where the top-level `activate`/`deactivate` exports
        // live). See `emit_plugin_abi_shim` and issue #5273.
        if is_dylib && !browser_eval {
            emit_plugin_abi_shim(llmod, hir, module_prefix);
        }
    }
    Ok(())
}

/// Whether `main` evaluates the program's modules under `js_run_entry`: an
/// executable that may take an uncaught error, or whose entry is an ES module
/// and that can queue jobs, since those run before the error is reported. A
/// program with top-level await keeps its errors in its async records
/// (`js_async_module_entry_reporting`), and WebAssembly keeps the direct calls.
fn evaluates_under_trap(hir: &HirModule, cross_module: &CrossModuleCtx, is_library: bool) -> bool {
    let reports_by_jobs = !cross_module.program_is_synchronous
        && entry_evaluates_as_esm(hir, cross_module)
        && !crate::stubs::snap_image_run();
    (cross_module.app_metadata.may_take_uncaught || reports_by_jobs)
        && !is_library
        && !cross_module.program_has_tla
        && !cross_module.target_triple.starts_with("wasm")
}

/// Whether the entry body is a function of its own and not part of `main`. The
/// collector reads the frame of `main` as long as the event loop runs, and the
/// registers and spill slots of a body inlined there would keep what the body
/// has given up.
pub(super) fn body_has_own_frame(
    hir: &HirModule,
    cross_module: &CrossModuleCtx,
    is_library: bool,
) -> bool {
    evaluates_under_trap(hir, cross_module, is_library)
        || (!is_library
            && !cross_module.program_is_synchronous
            && !cross_module.target_triple.starts_with("wasm")
            && !crate::stubs::snap_image_run())
}

/// The function that evaluates the program for `main`.
fn entry_start_name(module_prefix: &str) -> String {
    format!("{module_prefix}__entry_start")
}

/// Defines `<prefix>__entry_start`. The dependencies (`call_dependencies`)
/// belong to the evaluation of the entry: a module that asks for the entry
/// meanwhile finds it running, and an error of theirs is the entry's.
/// `<prefix>__init` evaluates the same for a worker, which has no `main`.
fn define_entry_start(
    llmod: &mut LlModule,
    hir: &HirModule,
    cross_module: &CrossModuleCtx,
    module_prefix: &str,
    call_dependencies: impl FnOnce(&mut crate::block::LlBlock),
) {
    let evaluate_name = format!("{module_prefix}__entry_evaluate");
    let evaluate = llmod.define_function(&evaluate_name, VOID, vec![]);
    evaluate.startup = true;
    let blk = evaluate.create_block("entry");
    if ns_populate::before_evaluation(cross_module) {
        let build = ns_populate::builder(hir, cross_module, module_prefix);
        blk.call_void(&build.expect("a namespace built ahead has a builder"), &[]);
    }
    call_dependencies(blk);
    if std::env::var_os("PERRY_SNAP_CENSUS").is_some_and(|v| !v.is_empty()) {
        blk.call_void("js_snap_entry_body", &[]);
    }
    blk.call_void(&format!("{module_prefix}__init_evaluate"), &[]);
    blk.ret_void();

    let start = llmod.define_function(entry_start_name(module_prefix), VOID, vec![]);
    start.startup = true;
    let blk = start.create_block("entry");
    module_init::emit_guarded_evaluation(blk, module_prefix, &evaluate_name);
}

const MAIN_ARGC: &str = "%argc";
const MAIN_ARGV: &str = "%argv";

/// Whether the generated entry is the C `main(int argc, char **argv)` the
/// platform's C runtime calls, so it can hand both to the runtime. A renamed
/// entry (`PERRY_ENTRY_SYMBOL`, e.g. the iOS/watchOS `_perry_user_main`) is
/// called with no arguments by its host shell. iOS, tvOS, watchOS and
/// visionOS keep `main()` too: the link step may rename `_main` afterwards
/// (`__perry_user_main` for the game loop, `_perry_main_init` for the Swift
/// shell, or an arm64_32 `ld -r -alias`), and those callers pass nothing.
/// They lose nothing: Rust's std reads argv there via `_NSGetArgv`. Android
/// and HarmonyOS keep `main()`: their entry is a library symbol that the JNI
/// bridge (`perry-ui-android`) and the ArkTS NAPI shim (`ohos_napi.rs`) call
/// with no arguments. wasm keeps `main()`: the rename to `__main_argc_argv`
/// would make wasi-libc fetch the arguments at startup, and Rust's std
/// already reads them there with `args_get`.
fn main_takes_argv(entry_name: &str, target_triple: &str) -> bool {
    entry_name == "main"
        && !target_triple.starts_with("wasm")
        && !matches!(
            super::helpers::target_os_of(target_triple),
            Some("wasi" | "ios" | "tvos" | "watchos" | "visionos" | "android" | "ohos")
        )
}

fn staticlib_asset_anchor_enabled(output_type: &str, target_triple: &str) -> bool {
    output_type == "staticlib" && !target_triple.starts_with("wasm32")
}

#[cfg(test)]
mod tests;

/// A native worker image (--native-worker-image): the one browser image with
/// per-agent module state. It defines no module initializer, so its readiness
/// guard is defined with the readiness probe.
pub(super) fn is_native_worker_image(
    llmod: &LlModule,
    hir: &perry_hir::Module,
    is_entry: bool,
    no_dependency_modules: bool,
) -> bool {
    hir.browser_code_type == Some(perry_hir::BrowserCodeType::Script)
        && llmod.program_has_worker
        && is_entry
        && no_dependency_modules
        && crate::codegen::worker_entries().is_empty()
}
