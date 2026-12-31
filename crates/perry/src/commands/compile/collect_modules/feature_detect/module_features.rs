//! What one module selects, and how the modules' selections make the program's.

use crate::commands::compile::CompilationContext;
use crate::commands::compile::dynamic_code::DynamicGroup;
use std::collections::BTreeSet;

macro_rules! module_features {
    ($($flag:ident,)*) => {
        /// The features one module selects by its own content. Each field is
        /// the [`CompilationContext`] field of its name.
        #[derive(Clone, Debug, Default, PartialEq, Eq)]
        pub(crate) struct ModuleFeatures {
            $(pub(super) $flag: bool,)*
            pub(super) native_module_imports: BTreeSet<String>,
            pub(super) reached_by_run_time_key: BTreeSet<DynamicGroup>,
        }

        impl ModuleFeatures {
            fn union_into(self, ctx: &mut CompilationContext) {
                $(ctx.$flag |= self.$flag;)*
                ctx.native_module_imports.extend(self.native_module_imports);
                ctx.reached_by_run_time_key.extend(self.reached_by_run_time_key);
            }
        }
    };
}

module_features! {
    crypto_names_open,
    global_object_escapes,
    has_opaque_imports,
    loads_builtins_by_value,
    may_take_uncaught,
    constructs_global_webfetch_class,
    names_crypto_library_member,
    names_global_webfetch_member,
    names_serve_member,
    needs_stdlib,
    needs_wasm_runtime,
    reaches_node_module_by_value,
    reaches_process_stdio,
    reads_console_or_process_member,
    reads_global_object_crypto,
    uses_bigint,
    uses_bun_file_capability,
    uses_child_process,
    uses_collation,
    uses_collections,
    uses_object_statics,
    uses_computed_member_keys,
    uses_crypto_builtins,
    uses_date,
    uses_date_computed_member_keys,
    uses_date_named,
    uses_dgram,
    uses_diagnostics,
    uses_dynamic_native_constants,
    uses_event_emitter,
    uses_event_target,
    uses_fetch,
    uses_file_handle_capability,
    uses_get_builtin_module,
    uses_global_atomics,
    uses_global_json,
    uses_global_math,
    uses_global_reflect,
    uses_global_text,
    uses_global_url,
    uses_global_webcrypto,
    uses_global_webfetch,
    uses_global_websocket,
    uses_intl_datetime,
    uses_intl_display_names,
    uses_intl_locale,
    uses_intl_namespace,
    uses_intl_segmenter,
    uses_iterators,
    uses_json_engine,
    uses_json_format,
    uses_messaging,
    uses_navigator,
    uses_node_test,
    uses_os,
    uses_perf_hooks,
    uses_performance_now,
    uses_proc_ipc,
    uses_promises,
    uses_proxy,
    uses_regex,
    uses_regex_unicode,
    uses_string_methods,
    uses_string_normalize,
    uses_temporal,
    uses_thread_codec,
    uses_turnloop,
    uses_typedarray,
    uses_upgrade_to_tls,
    uses_url,
    uses_web_compression_stream,
    uses_zlib_brotli,
    uses_zlib_zstd,
}

impl ModuleFeatures {
    /// Add what `module` selects to the program's features, with what two
    /// modules select only together. A feature is only ever turned on, so the
    /// order of the modules does not matter.
    pub(super) fn add_to(self, ctx: &mut CompilationContext, module: &perry_hir::Module) {
        self.union_into(ctx);
        ctx.declares_tools |= !module.tools.is_empty();
        // `Date[key]` can name `toTemporalInstant`. A `Date` reached only through
        // an escaped global object is the global escape's reach instead.
        if ctx.uses_date_named && ctx.uses_date_computed_member_keys {
            ctx.reached_by_run_time_key.insert(DynamicGroup::Temporal);
        }
        if ctx.uses_bun_file_capability && ctx.uses_computed_member_keys {
            ctx.uses_json_engine = true;
        }
        if ctx.native_browser_code_type.is_none() {
            // `const B = Bun; B.serve(...)`: the `node:http` server behind it.
            if ctx.names_serve_member && ctx.native_module_imports.contains("bun") {
                ctx.native_module_imports.insert("http".to_string());
            }
            // The FileHandle's `readableWebStream` under a run-time key.
            if ctx.uses_file_handle_capability && ctx.uses_computed_member_keys {
                ctx.needs_stdlib = true;
                ctx.native_module_imports.insert("stream/web".to_string());
            }
            // The global object's `crypto` in one module, a member that lives
            // in the library in another.
            if ctx.reads_global_object_crypto && ctx.names_crypto_library_member {
                ctx.needs_stdlib = true;
                ctx.uses_crypto_builtins = true;
            }
            // The lowered HIR keeps no trace of what a name is bound to; the
            // scan of the AST resolved it. The names of a full reach, or of an
            // escaped global object, can each be a key of it.
            let reads_fetch_global = ctx.global_object_escapes
                || ctx.realm_reach.is_full()
                || super::FETCH_GLOBALS
                    .iter()
                    .any(|name| ctx.realm_reach.names.contains(*name));
            ctx.uses_fetch |= ctx.constructs_global_webfetch_class && reads_fetch_global;
            // The result of a `fetch()` has the fetch types' methods.
            if ctx.uses_fetch || (ctx.names_global_webfetch_member && reads_fetch_global) {
                ctx.uses_global_webfetch = true;
                ctx.needs_stdlib = true;
            }
        }
        if std::env::var_os("PERRY_FETCH_DIAG").is_some() {
            eprintln!(
                "[perry-fetch-diag] module hir.uses_fetch={} -> ctx.uses_fetch={}",
                module.uses_fetch, ctx.uses_fetch
            );
        }
    }
}
