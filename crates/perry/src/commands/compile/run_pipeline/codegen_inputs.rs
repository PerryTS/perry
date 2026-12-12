//! Program-wide codegen inputs read once, before module codegen: native
//! library FFI signatures, JS module specifiers, the i18n snapshot and the
//! object-cache switches.

use super::*;

/// Program-wide inputs every module's codegen options and cache key read.
pub(super) struct CodegenInputs {
    pub(super) js_module_specifiers: Vec<String>,
    pub(super) i18n_snapshot: Option<
        std::sync::Arc<(
            Vec<String>,
            usize,
            usize,
            Vec<String>,
            usize,
            Vec<(String, String)>,
        )>,
    >,
    pub(super) verify_native_regions: bool,
    pub(super) disable_buffer_fast_path: bool,
    pub(super) cache_enabled: bool,
}

pub(super) fn collect(
    args: &CompileArgs,
    ctx: &CompilationContext,
    i18n_config: &Option<perry_transform::i18n::I18nConfig>,
    i18n_table: &Option<perry_transform::i18n::I18nStringTable>,
    typed_feedback: &Option<perry_codegen::typed_feedback_profile::Session>,
) -> CodegenInputs {
    // Pre-compute JS module specifiers in canonical order before this
    // graph-wide list is cloned into every module's CompileOptions and
    // object-cache key.
    let mut js_module_specifiers: Vec<String> = ctx.js_modules.keys().cloned().collect();
    js_module_specifiers.sort();

    // Compile native modules in parallel using rayon

    // Snapshot i18n data from main thread so rayon workers can access it.
    // The `default_locale_idx` is required by the LLVM backend to resolve
    // `Expr::I18nString` against the right translation row at compile time
    // — without it the lowering would either fall back to the verbatim key
    // or guess locale 0.
    //
    // Tier 4.6 (v0.5.336): wrapped in `Arc` so the per-module clone in
    // the par_iter() worker below is a cheap reference bump instead of
    // duplicating the (potentially large) `Vec<String>` of every
    // translated string. Pre-fix, a project with N modules cloned the
    // full translations Vec N times during codegen.
    #[allow(clippy::type_complexity)]
    let i18n_snapshot: Option<
        std::sync::Arc<(
            Vec<String>,
            usize,
            usize,
            Vec<String>,
            usize,
            Vec<(String, String)>,
        )>,
    > = i18n_table.as_ref().map(|table| {
        // `[i18n.currencies]` rides along so the entry module's `main`
        // prelude can bake the `perry_i18n_set_currencies` call. Sorted
        // for a deterministic object-cache key (the config is a HashMap).
        let mut currencies: Vec<(String, String)> = i18n_config
            .as_ref()
            .map(|c| {
                c.currencies
                    .iter()
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect()
            })
            .unwrap_or_default();
        currencies.sort();
        std::sync::Arc::new((
            table.translations.clone(),
            table.keys.len(),
            table.locale_count,
            table.locale_codes.clone(),
            table.default_locale_idx,
            currencies,
        ))
    });

    // V2.2: Per-module object cache at `<cache_dir>/objects/<target>/<key>.o`.
    // Disabled when the user passed `--no-cache`, when `PERRY_NO_CACHE=1`, or
    // when native-region verification is enabled and lowering must run.
    // Key derivation: `compute_object_cache_key(opts, source_hash, perry_version)`.
    let cache_env_disabled = std::env::var("PERRY_NO_CACHE").ok().as_deref() == Some("1");
    let verify_native_regions = args.verify_native_regions
        || args.explain_lowering
        || std::env::var("PERRY_VERIFY_NATIVE_REGIONS").ok().as_deref() == Some("1");
    let disable_buffer_fast_path = args.disable_buffer_fast_path
        || std::env::var("PERRY_DISABLE_BUFFER_FAST_PATH")
            .ok()
            .as_deref()
            == Some("1");
    let cache_enabled = std::env::var_os("PERRY_REACH_REPORT").is_none()
        && !perry_codegen::codegen::cteval::enabled()
        && std::env::var_os(super::super::source_need::KNOB).is_none()
        && !args.no_cache
        && !cache_env_disabled
        && !verify_native_regions
        && typed_feedback.is_none()
        && !perry_codegen::fallback_diag::enabled();
    CodegenInputs {
        js_module_specifiers,
        i18n_snapshot,
        verify_native_regions,
        disable_buffer_fast_path,
        cache_enabled,
    }
}

pub(super) fn ffi_functions(
    ctx: &CompilationContext,
) -> Vec<(
    String,
    Vec<perry_api_manifest::NativeAbiType>,
    perry_api_manifest::NativeAbiType,
)> {
    // Pre-compute native library FFI functions
    let ffi_functions: Vec<(
        String,
        Vec<perry_api_manifest::NativeAbiType>,
        perry_api_manifest::NativeAbiType,
    )> = ctx
        .native_libraries
        .iter()
        .flat_map(|lib| {
            lib.functions
                .iter()
                .map(|f| (f.name.clone(), f.params.clone(), f.returns.clone()))
        })
        .collect();
    ffi_functions
}
