//! The `run_with_parse_cache` compile orchestrator (pure code move).
//!
//! This is the full driver that lowers, codegens, links, and packages a
//! TypeScript program. It was relocated wholesale out of `compile.rs` to keep
//! the trunk small; all helpers it relies on live in sibling modules and are
//! reached via `use super::*`.

use super::*;

#[cfg(any(
    not(feature = "backend-wasm"),
    not(feature = "backend-swiftui"),
    not(feature = "backend-glance"),
    not(feature = "backend-wear-tiles")
))]
use super::helpers::backend_disabled_msg;

use anyhow::{anyhow, bail, Context, Result};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use crate::OutputFormat;

mod codegen_helpers;
use codegen_helpers::{configured_module_codegen_threads, namespace_local_function_wrapper_symbol};

mod dylib_target;
mod link_stage;
mod module_options;
use dylib_target::{apple_dylib_cross_target, apple_sdk_sysroot, verify_dylib_target_linkable};

/// #5916: how many `export { X } from "src"` hops to follow when resolving an
/// imported name back to the module that actually declares it. Barrel chains in
/// the wild are a handful of levels deep at most; the cap is a belt-and-braces
/// stop so a pathological (or cyclic) re-export graph can never spin forever.
const MAX_REEXPORT_HOPS: usize = 16;

/// Design §4.4: a module's emitted registry symbols (or a cached object's
/// manifest) must name only providers the HIR pass put in the link set.
fn is_wrapped_cjs(module: &perry_hir::Module) -> bool {
    module
        .init
        .iter()
        .any(|stmt| matches!(stmt, perry_hir::Stmt::Let { name, .. } if name == "_cjs"))
}

fn check_module_providers(
    providers: &perry_codegen::ext_registry::ProviderSet,
    module: &str,
    symbols: &[&str],
) -> Result<(), String> {
    perry_codegen::ext_registry::check_emitted_providers(providers, module, symbols.iter().copied())
}

#[cfg(test)]
mod explicit_target_validation_tests {
    use super::{validate_explicit_target, BACKEND_TARGET_NAME_GROUPS};

    // Issue #13717: an unrecognized explicit --target used to fall through to
    // the host triple (e.g. Mach-O arm64 objects for linux-x86_64 misspellings
    // on an arm64 Mac). Misspellings must be rejected independently of what
    // the compile host happens to be — hence no host-related assumptions here.
    #[test]
    fn unknown_explicit_target_names_are_rejected() {
        for bad in [
            "linux-x86_64-typo",
            "linuxx",
            "linux_win64",
            "macoz",
            "windows11",
        ] {
            let err = validate_explicit_target(Some(bad)).unwrap_err().to_string();
            assert!(err.contains(bad), "error must name the bad value: {err}");
            // The diagnostic must list the accepted names, so a typo can be
            // self-corrected without reading docs.
            assert!(
                err.contains("linux-x86_64"),
                "error must list targets: {err}"
            );
        }
    }

    // Union pin: every name on either side of the gate (resolver aliases and
    // backend dispatch names) must be accepted. A target added to one side
    // without the other then fails here instead of silently turning into "an
    // unknown target at the CLI".
    #[test]
    fn every_documented_target_name_is_accepted_by_the_gate() {
        for name in perry_codegen::TARGET_NAMES.iter().chain(
            BACKEND_TARGET_NAME_GROUPS
                .iter()
                .flat_map(|group| group.iter()),
        ) {
            assert!(validate_explicit_target(Some(*name)).is_ok(), "{name}");
        }
    }

    // Regression specific to this fix: dispatch-only targets resolve to `None`
    // in `resolve_target_triple` and must NOT be rejected for it.
    #[test]
    fn dispatch_only_target_names_are_not_rejected() {
        assert!(validate_explicit_target(Some("web")).is_ok());
        assert!(validate_explicit_target(Some("wearos-tile")).is_ok());
    }

    #[test]
    fn absent_and_known_target_names_are_accepted() {
        assert!(validate_explicit_target(None).is_ok());
        for name in [
            "linux",
            "linux-x86_64",
            "linux-arm64",
            "wasi",
            "wasip1",
            "web",
            "wasm",
            "ios-widget",
            "watchos-widget-simulator",
            "wearos-tile",
        ] {
            assert!(validate_explicit_target(Some(name)).is_ok(), "{name}");
        }
    }
}

fn validate_module_ffi_symbols(
    routing: &perry_codegen::NativeRouting,
    module: &str,
    source: &str,
    symbols: &[&str],
) -> Result<(), String> {
    routing
        .validate_ffi_symbols(symbols.iter().copied())
        .map_err(|error| {
            format!("{source} module '{module}' has no provider for a native symbol:\n{error}")
        })
}

#[cfg(test)]
mod namespace_local_function_symbol_tests {
    use super::namespace_local_function_wrapper_symbol;

    #[test]
    fn uses_injective_function_component_for_dynamic_namespace_entries() {
        let dollar = namespace_local_function_wrapper_symbol("chunk.js", "$a");
        let underscore = namespace_local_function_wrapper_symbol("chunk.js", "_a");

        assert_eq!(dollar, "__perry_wrap_perry_fn_chunk_js__.u24a");
        assert_eq!(underscore, "__perry_wrap_perry_fn_chunk_js___a");
        assert_ne!(dollar, underscore);
    }
}

#[cfg(test)]
mod native_symbol_admission_tests {
    use super::validate_module_ffi_symbols;
    use perry_codegen::{NativeProvider, NativeRouting};

    fn disabled_http() -> NativeRouting {
        NativeRouting::new([
            (
                "http".into(),
                NativeProvider::Bundled("perry_ext_http".into()),
            ),
            (
                "https".into(),
                NativeProvider::Bundled("perry_ext_http".into()),
            ),
            (
                "http2".into(),
                NativeProvider::Bundled("perry_ext_http".into()),
            ),
        ])
    }

    #[test]
    fn fresh_capture_and_warm_cache_manifest_apply_the_same_symbol_admission() {
        let routing = disabled_http();
        let fresh =
            validate_module_ffi_symbols(&routing, "entry.ts", "compiled", &["js_bun_serve"])
                .expect_err("fresh capture must reject the unavailable wrapper symbol");
        assert!(fresh.contains("js_bun_serve") && fresh.contains("perry_ext_http"));

        // Exercise the same sidecar read used by the object-cache hit path.
        let root = tempfile::tempdir().unwrap();
        let cache = crate::commands::compile::ObjectCache::new(root.path(), "test-target", true);
        let key = 0x1215_6001;
        cache.store_ffi_manifest(key, &["js_bun_serve"]);
        cache.store_static_seeds(key, &[]);
        cache
            .store_and_get_path(key, b"cached object")
            .expect("write cache object");
        let (_, cached_symbols, _) = cache
            .lookup_path_with_ffi(key)
            .expect("complete object cache entry");
        let cached_refs: Vec<&str> = cached_symbols.iter().map(String::as_str).collect();
        let warm = validate_module_ffi_symbols(&routing, "entry.ts", "cached", &cached_refs)
            .expect_err("warm cache manifest must reject the unavailable wrapper symbol");
        assert!(warm.contains("js_bun_serve") && warm.contains("perry_ext_http"));

        assert!(validate_module_ffi_symbols(
            &routing,
            "entry.ts",
            "compiled",
            &["js_array_push_f64", "unknown_symbol"],
        )
        .is_ok());
    }
}

/// Callables codegen emits for `module`: functions plus every class member
/// body.
fn module_codegen_callable_count(module: &perry_hir::Module) -> usize {
    let class_callables: usize = module
        .classes
        .iter()
        .map(|class| {
            usize::from(class.constructor.is_some())
                + class.methods.len()
                + class.static_methods.len()
                + class.computed_members.len()
                + class.getters.len()
                + class.setters.len()
        })
        .sum();
    module.functions.len() + class_callables
}

/// Peak memory a module's codegen job is charged before it starts (see
/// `perry_codegen::workers::module_memory_estimate`).
fn module_codegen_memory_estimate(path: &Path, module: &perry_hir::Module) -> u64 {
    let source_bytes = fs::metadata(path)
        .map(|metadata| metadata.len())
        .unwrap_or(0);
    perry_codegen::workers::module_memory_estimate(
        source_bytes,
        module_codegen_callable_count(module),
    )
}

struct ModuleCodegenCompletion<'a> {
    completed: &'a AtomicUsize,
    total: usize,
    started: Instant,
    enabled: bool,
}

impl Drop for ModuleCodegenCompletion<'_> {
    fn drop(&mut self) {
        let done = self.completed.fetch_add(1, Ordering::Relaxed) + 1;
        if !self.enabled || self.total == 0 {
            return;
        }
        let report_step = (self.total / 20).max(1);
        if done != self.total && done % report_step != 0 {
            return;
        }
        let elapsed = self.started.elapsed().as_secs_f64();
        let eta = if done < self.total {
            elapsed * self.total.saturating_sub(done) as f64 / done as f64
        } else {
            0.0
        };
        eprintln!(
            "[perry] codegen: modules finished {done}/{} ({:.0}%; {:.1} min elapsed; ETA ~{:.1} min)",
            self.total,
            done as f64 * 100.0 / self.total as f64,
            elapsed / 60.0,
            eta / 60.0
        );
    }
}

/// Builds the complete codegen view of a foreign HIR class.
///
/// Callers choose only the import binding (when the route introduces one) and
/// the already-resolved defining-module prefix.  All other metadata must
/// describe the class definition itself, so keeping it here prevents import
/// routes from drifting as `ImportedClass` gains fields.
fn imported_class_from_hir(
    class: &perry_hir::Class,
    source_prefix: String,
    local_alias: Option<String>,
    proven_this_method_names: Vec<String>,
    proven_this_tower_method_names: Vec<String>,
) -> perry_codegen::ImportedClass {
    let ctor_abi = perry_codegen::context_free_ctor_abi(class).unwrap_or_default();
    perry_codegen::ImportedClass {
        name: class.name.clone(),
        local_alias,
        namespace: None,
        source_prefix,
        // Filled from the defining module's constructor contract after all
        // import routes have been prepared, before cache lookup or codegen.
        constructor_param_count: class
            .constructor
            .as_ref()
            .map_or(0, |ctor| ctor.params.len()),
        has_own_constructor: class.constructor.is_some(),
        // Trailing array slots this class's own constructor declares. A
        // no-own-ctor class emits a positional forwarder, so it reports none
        // until the constructor contract resolves its ancestor's ABI (#10484).
        constructor_has_rest: ctor_abi.has_rest,
        constructor_has_synthetic_arguments: ctor_abi.has_synthetic_arguments,
        has_instance_fields: !class.fields.is_empty(),
        method_names: class
            .methods
            .iter()
            .map(|method| method.name.clone())
            .collect(),
        proven_this_method_names,
        proven_this_tower_method_names,
        method_return_types: class
            .methods
            .iter()
            .map(|method| method.return_type.clone())
            .collect(),
        method_param_counts: class
            .methods
            .iter()
            .map(|method| method.params.len())
            .collect(),
        method_has_rest: class
            .methods
            .iter()
            .map(|method| method.params.iter().any(|param| param.is_rest))
            .collect(),
        method_has_synthetic_arguments: class
            .methods
            .iter()
            .map(|method| {
                method
                    .params
                    .last()
                    .is_some_and(|param| param.arguments_object.is_some())
            })
            .collect(),
        method_arguments_length_only: class
            .methods
            .iter()
            .map(perry_codegen::method_supports_arguments_length_direct_abi)
            .collect(),
        static_field_names: class
            .static_fields
            .iter()
            .filter(|field| field.key_expr.is_none())
            .map(|field| field.name.clone())
            .collect(),
        static_method_names: class
            .static_methods
            .iter()
            .map(|method| method.name.clone())
            .collect(),
        static_method_return_types: class
            .static_methods
            .iter()
            .map(|method| method.return_type.clone())
            .collect(),
        static_method_param_counts: class
            .static_methods
            .iter()
            .map(|method| method.params.len())
            .collect(),
        static_method_has_rest: class
            .static_methods
            .iter()
            .map(|method| method.params.iter().any(|param| param.is_rest))
            .collect(),
        static_method_has_user_rest: class
            .static_methods
            .iter()
            .map(|method| {
                method
                    .params
                    .iter()
                    .any(|param| param.is_rest && param.arguments_object.is_none())
            })
            .collect(),
        static_method_has_synthetic_arguments: class
            .static_methods
            .iter()
            .map(|method| {
                method
                    .params
                    .last()
                    .is_some_and(|param| param.arguments_object.is_some())
            })
            .collect(),
        getter_names: class.getters.iter().map(|(name, _)| name.clone()).collect(),
        getter_return_types: class
            .getters
            .iter()
            .map(|(_, getter)| getter.return_type.clone())
            .collect(),
        setter_names: class.setters.iter().map(|(name, _)| name.clone()).collect(),
        parent_name: class.extends_name.clone(),
        field_names: class
            .fields
            .iter()
            .filter(|field| field.key_expr.is_none())
            .map(|field| field.name.clone())
            .collect(),
        field_types: class
            .fields
            .iter()
            .filter(|field| field.key_expr.is_none())
            .map(|field| field.ty.clone())
            .collect(),
        source_class_id: Some(class.id),
        return_shape_imports: Vec::new(),
        object_literal: None,
    }
}

fn imported_object_literal_from_capability(
    capability: &perry_codegen::ExportedObjectLiteralCapability,
    source_prefix: String,
    source_export_name: String,
    local_binding: String,
) -> perry_codegen::ImportedClass {
    // Keep the anonymous shape distinct from user-visible class/import names
    // in the consumer while retaining the producer's class name for external
    // keys/constructor symbol formation.
    let receiver_class_name = format!(
        "__ImportedObject_{}_{}_{}",
        source_prefix, capability.global_id, local_binding
    );
    perry_codegen::ImportedClass {
        name: capability.class_name.clone(),
        local_alias: Some(receiver_class_name.clone()),
        namespace: None,
        source_prefix: source_prefix.clone(),
        constructor_param_count: capability.field_names.len(),
        has_own_constructor: true,
        constructor_has_rest: false,
        constructor_has_synthetic_arguments: false,
        has_instance_fields: !capability.field_names.is_empty(),
        method_names: Vec::new(),
        proven_this_method_names: Vec::new(),
        proven_this_tower_method_names: Vec::new(),
        method_return_types: Vec::new(),
        method_param_counts: Vec::new(),
        method_has_rest: Vec::new(),
        method_has_synthetic_arguments: Vec::new(),
        method_arguments_length_only: Vec::new(),
        static_field_names: Vec::new(),
        static_method_names: Vec::new(),
        static_method_return_types: Vec::new(),
        static_method_param_counts: Vec::new(),
        static_method_has_rest: Vec::new(),
        static_method_has_user_rest: Vec::new(),
        static_method_has_synthetic_arguments: Vec::new(),
        getter_names: Vec::new(),
        getter_return_types: Vec::new(),
        setter_names: Vec::new(),
        parent_name: None,
        field_names: capability.field_names.clone(),
        field_types: vec![perry_hir::types::Type::Any; capability.field_names.len()],
        source_class_id: Some(capability.class_id),
        return_shape_imports: Vec::new(),
        object_literal: Some(perry_codegen::ImportedObjectLiteral {
            local_binding,
            source_export_name,
            source_prefix,
            receiver_class_name,
            source_global_id: capability.global_id,
            final_shape: capability.final_shape.clone(),
            methods: capability.methods.clone(),
        }),
    }
}

fn proven_this_methods_for_import(
    class: &perry_hir::Class,
    published: &std::collections::HashMap<usize, Vec<String>>,
) -> Vec<String> {
    published
        .get(&(class as *const perry_hir::Class as usize))
        .cloned()
        .unwrap_or_default()
}

/// Collect class names reachable through a declared type. Imported class
/// metadata is non-owning compile-time information, so following container,
/// object, and callable types is conservative: it can make a later derived
/// value eligible for guarded dispatch without creating a runtime import or
/// changing module initialization order. For callable values only the result
/// type is reachable; parameter types do not describe anything the consumer
/// receives and must not expand its class metadata.
fn collect_named_class_refs(
    ty: &perry_hir::types::Type,
    refs: &mut std::collections::BTreeSet<String>,
) {
    use perry_hir::types::Type;

    match ty {
        Type::Named(name) => {
            refs.insert(name.clone());
        }
        Type::Generic { base, type_args } => {
            refs.insert(base.clone());
            for arg in type_args {
                collect_named_class_refs(arg, refs);
            }
        }
        Type::Array(element) | Type::Promise(element) => {
            collect_named_class_refs(element, refs);
        }
        Type::Tuple(elements) | Type::Union(elements) => {
            for element in elements {
                collect_named_class_refs(element, refs);
            }
        }
        Type::Object(object) => {
            if let Some(name) = &object.name {
                refs.insert(name.clone());
            }
            for property in object.properties.values() {
                collect_named_class_refs(&property.ty, refs);
            }
            if let Some(index) = &object.index_signature {
                collect_named_class_refs(index, refs);
            }
        }
        Type::Function(function) => {
            collect_named_class_refs(&function.return_type, refs);
        }
        Type::Void
        | Type::Null
        | Type::Boolean
        | Type::Number
        | Type::Int32
        | Type::BigInt
        | Type::String
        | Type::StringLiteral(_)
        | Type::Symbol
        | Type::Any
        | Type::Unknown
        | Type::Never
        | Type::TypeVar(_) => {}
    }
}

#[cfg(test)]
mod imported_class_return_type_tests {
    use super::collect_named_class_refs;
    use perry_hir::types::{FunctionType, Type};

    #[test]
    fn follows_callable_results_without_importing_parameter_classes() {
        let ty = Type::Function(FunctionType {
            params: vec![("input".into(), Type::Named("InputOnly".into()), false)],
            return_type: Box::new(Type::Array(Box::new(Type::Named("Returned".into())))),
            is_async: false,
            is_generator: false,
        });
        let mut refs = std::collections::BTreeSet::new();

        collect_named_class_refs(&ty, &mut refs);

        assert_eq!(refs.into_iter().collect::<Vec<_>>(), ["Returned"]);
    }
}

/// `--target` names routed to a dedicated codegen backend by the dispatch
/// arms inside [`run_with_parse_cache`], instead of going through the
/// [`perry_codegen::resolve_target_triple`] alias table. Each literal appears
/// exactly once, here; the dispatch and [`validate_explicit_target`] both read
/// these lists so backend target coverage cannot drift (#13717).
const WEB_TARGET_NAMES: &[&str] = &["web", "wasm"];
const IOS_WIDGET_TARGET_NAMES: &[&str] = &["ios-widget", "ios-widget-simulator"];
const WATCHOS_WIDGET_TARGET_NAMES: &[&str] = &["watchos-widget", "watchos-widget-simulator"];
const ANDROID_WIDGET_TARGET_NAMES: &[&str] = &["android-widget"];
const WEAROS_TILE_TARGET_NAMES: &[&str] = &["wearos-tile"];

const BACKEND_TARGET_NAME_GROUPS: &[&[&str]] = &[
    WEB_TARGET_NAMES,
    IOS_WIDGET_TARGET_NAMES,
    WATCHOS_WIDGET_TARGET_NAMES,
    ANDROID_WIDGET_TARGET_NAMES,
    WEAROS_TILE_TARGET_NAMES,
];

/// #13717: reject an unknown explicit `--target NAME` before anything is
/// compiled. `resolve_target_triple` returns `None` for unrecognized names, and
/// every consumer then fell through to the host triple (e.g. a misspelled
/// Linux target on an arm64 Mac emitted Mach-O arm64 objects). A name is
/// accepted when it is a `perry_codegen::TARGET_NAMES` alias (a feature-gated
/// one like `wasi` is still known; the resolver rejects it later, with the
/// right diagnostic) or is dispatched to a dedicated backend. Absence of
/// `--target` keeps the host default, unchanged.
fn validate_explicit_target(target: Option<&str>) -> Result<()> {
    let Some(name) = target else {
        return Ok(());
    };
    let is_backend_target = BACKEND_TARGET_NAME_GROUPS
        .iter()
        .flat_map(|group| group.iter())
        .any(|known| *known == name);
    if is_backend_target || perry_codegen::TARGET_NAMES.contains(&name) {
        return Ok(());
    }
    let mut supported = perry_codegen::TARGET_NAMES.to_vec();
    supported.extend(
        BACKEND_TARGET_NAME_GROUPS
            .iter()
            .flat_map(|group| group.iter())
            .copied(),
    );
    bail!(
        "--target '{name}': unknown target name. Supported targets: {}.",
        supported.join(", "),
    )
}

/// Same as [`run`] but accepts an optional in-memory [`ParseCache`] that
/// `perry dev` uses to reuse parsed ASTs across rebuilds in a single session.
/// Pass `None` for the batch-compile path.
pub fn run_with_parse_cache(
    args: CompileArgs,
    mut parse_cache: Option<&mut ParseCache>,
    format: OutputFormat,
    use_color: bool,
    verbose: u8,
) -> Result<CompileResult> {
    // #13953: `wasm32-wasip2` / `wasip2` / `wasm32-wasip1` name Perry's WASI
    // targets; fold them first so every later `args.target` read sees one name.
    let mut args = args;
    args.target = super::wasi_flavour::canonical_target(args.target.take())?;
    // #13717: fail an unrecognized explicit `--target` up-front, before any
    // object is emitted for the host triple.
    validate_explicit_target(args.target.as_deref())?;
    #[cfg(feature = "target-wasi")]
    if args.target.as_deref() == Some("wasi") {
        perry_codegen::wasi_toolchain::check()?;
    }
    if perry_codegen::verify_facts::enabled() {
        std::env::set_var("PERRY_NO_CACHE", "1");
        perry_codegen::verify_facts::reset();
        // Life claims need the collector hooks of the instrumented variant.
        perry_codegen::verify_facts::set_instrumented_variant(
            super::optimized_libs::instrumented_variant_requested(),
        );
    }
    // The lifetime measurement's hooks (`PERRY_LIFE_MEASURE`, an instrument
    // knob) exist only in the instrumented variant, which the knob selects.
    if perry_codegen::verify_facts::life_measure_requested() {
        perry_codegen::verify_facts::set_instrumented_variant(
            super::optimized_libs::instrumented_variant_requested(),
        );
    }
    // The lifetime census (`PERRY_LIFE_CENSUS`) writes its rows from codegen;
    // a cache hit skips codegen and would leave the census silently empty.
    // It changes no emitted byte, so it is not a cache key; it forces the
    // uncached path instead.
    if perry_codegen::life_census_enabled() {
        std::env::set_var("PERRY_NO_CACHE", "1");
    }
    if perry_codegen::fallback_diag::enabled() {
        perry_codegen::fallback_diag::reset();
    }
    let typed_feedback = super::typed_feedback_profile::prepare(&args)?;

    // #4826: fold `--libc musl` into the effective target up-front (before any
    // downstream code reads `args.target`) so the rest of the pipeline only
    // ever sees the concrete `linux-musl` triple family.
    args.target = apply_libc_to_target(args.target.take(), args.libc.as_deref())?;

    // `--source-root` / `PERRY_SOURCE_ROOT`: bake module source paths relative
    // to a root so the output does not depend on the build directory. Resolved
    // into `args` first so the build-cache key sees the effective value, and
    // held for the whole compile (HIR lowering, wrapper generation and
    // codegen all read the process-global remap).
    if args.source_root.is_none() {
        args.source_root = std::env::var_os("PERRY_SOURCE_ROOT")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from);
    }
    if args.source_root_target.is_none() {
        args.source_root_target = std::env::var("PERRY_SOURCE_ROOT_TARGET")
            .ok()
            .filter(|v| !v.is_empty());
    }
    let _source_remap = match args.source_root.as_deref() {
        Some(root) => {
            let canonical_root = fs::canonicalize(root)
                .with_context(|| format!("--source-root: cannot resolve {}", root.display()))?;
            if !canonical_root.is_dir() {
                bail!("--source-root: {} is not a directory", root.display());
            }
            let target = args.source_root_target.as_deref().unwrap_or("/");
            if !target.starts_with('/') {
                bail!("--source-root-target must be an absolute '/' path, got {target:?}");
            }
            Some(perry_hir::source_remap::install(
                perry_hir::source_remap::SourceRemap::new(canonical_root, target),
            ))
        }
        None => None,
    };

    // Long native builds must never look hung. The codegen crate owns the
    // detailed phase/unit reporter; enable it for human-readable CLI output
    // and keep JSON output machine-clean.
    if std::env::var_os("PERRY_CODEGEN_PROGRESS").is_none() {
        std::env::set_var(
            "PERRY_CODEGEN_PROGRESS",
            if matches!(format, OutputFormat::Text) {
                "1"
            } else {
                "0"
            },
        );
    }

    // #1663: make `--debug-symbols` retain a symbol table on every native
    // target, not just emit a PDB on Windows. Previously the flag was a no-op
    // on Linux/macOS, so a SIGSEGV in a compiled service (e.g. the Fastify +
    // @perryts/mysql crash reported in #1663) symbolized to an unreadable wall
    // of `??`, making runtime crashes nearly impossible to report. The
    // canonical knob for "keep symbols" is the PERRY_DEBUG_SYMBOLS env var,
    // which the codegen (`-g`/DWARF), the object-cache key, and the final
    // `strip` step already all honor. Promote the flag to that env var here —
    // single-threaded, before module codegen spawns rayon workers — so every
    // layer observes it uniformly. Only set (never unset): the flag is an
    // explicit opt-in, and a `perry dev` session that asked for symbols once
    // wants them for the rest of the session.
    let _unit_objects = post_link::begin_debug_symbols(&args);

    // #10574: `--function-source=header` elides function bodies from the
    // image. Promote to `PERRY_FUNCTION_SOURCE` before rayon codegen so
    // the object-cache key and the string-pool emitter observe one knob.
    // Only set (never unset): an already-exported env value wins, matching
    // `--debug-symbols` / `PERRY_DEBUG_SYMBOLS`.
    // Precedence is CLI flag > env, matching `--cache-dir`/`PERRY_CACHE_DIR`
    // and the rest of the CLI. An explicit `--function-source` always wins;
    // only an omitted flag defers to an exported `PERRY_FUNCTION_SOURCE`.
    match args.function_source.as_deref() {
        Some(value) => std::env::set_var("PERRY_FUNCTION_SOURCE", value),
        None => {
            // An unknown exported value used to silently select full source, so
            // a typo (`headeer`) quietly produced a binary with every function
            // body retained and no diagnostic. `--function-source` is validated
            // by clap; the env var has to be validated here.
            if let Some(value) = std::env::var_os("PERRY_FUNCTION_SOURCE") {
                let value = value.to_string_lossy().trim().to_string();
                if !matches!(value.as_str(), "full" | "header" | "elide") {
                    anyhow::bail!(
                        "PERRY_FUNCTION_SOURCE must be `full` or `header` (got `{value}`)"
                    );
                }
            }
        }
    }

    // Function layout (`perry_codegen::function_order`): a recording build or
    // a recorded order, program-wide like the Worker flag. Set before module
    // codegen; the object-cache key and the link read it back.
    let function_layout = if args.record_function_order {
        perry_codegen::FunctionLayout::Record
    } else if let Some(path) = &args.function_order {
        let text = std::fs::read_to_string(path)
            .with_context(|| format!("reading --function-order {}", path.display()))?;
        perry_codegen::FunctionLayout::Order(std::sync::Arc::new(
            perry_codegen::FunctionOrder::parse(&text),
        ))
    } else {
        perry_codegen::FunctionLayout::Default
    };
    perry_codegen::set_program_function_layout(function_layout);

    // `--report-size` needs a symbol table to attribute size by crate, but not
    // full DWARF — reuse the lighter `PERRY_KEEP_SYMBOLS` strip-skip knob
    // rather than `PERRY_DEBUG_SYMBOLS`, so asking for a size report doesn't
    // also pay for `-g` debug info it has no use for.
    if args.report_size && std::env::var_os("PERRY_KEEP_SYMBOLS").is_none() {
        std::env::set_var("PERRY_KEEP_SYMBOLS", "1");
    }

    // #6125: resolve the CPU-baseline knob (`--march` / env / perry.toml
    // `[build] march` / `[build] native_tuning`) into the canonical
    // PERRY_TARGET_CPU env var, exactly like `--debug-symbols` above.
    // Codegen's clang invocation and the object/build cache keys read that
    // one var. Unset means the target triple's fixed baseline (x86-64-v3 on
    // x86-64), never the build box's CPU; `native` is an explicit opt-in.
    bootstrap::promote_cpu_baseline_env(&args);

    // `--trace <stages>` consolidates the scattered debug-dump knobs into one
    // flag. Parse it up-front (single-threaded, before codegen spawns rayon
    // workers) so the `llvm` stage can promote itself to the env vars the
    // codegen + linker already honor, exactly like `--debug-symbols` above.
    // `--focus NAME` alone implies `hir` — asking to focus something with no
    // stage selected obviously means "show me that function's HIR".
    let trace_stages: std::collections::HashSet<String> = args
        .trace
        .as_deref()
        .map(|s| {
            s.split(',')
                .map(|t| t.trim().to_ascii_lowercase())
                .filter(|t| !t.is_empty())
                .collect()
        })
        .unwrap_or_default();
    let trace_all = trace_stages.contains("all");
    let trace_hir = trace_all
        || trace_stages.contains("hir")
        || args.print_hir
        || (trace_stages.is_empty() && args.focus.is_some());
    let trace_llvm = trace_all || trace_stages.contains("llvm");
    if trace_llvm {
        // Land .ll files in a predictable per-build directory so the user
        // doesn't have to remember PERRY_SAVE_LL / PERRY_LLVM_KEEP_IR. Don't
        // clobber an explicit env override.
        if std::env::var_os("PERRY_SAVE_LL").is_none() {
            // Absolute path: codegen runs the .ll write on rayon workers whose
            // cwd we don't want to depend on. Join against cwd up-front.
            let dir = std::env::current_dir()
                .unwrap_or_else(|_| PathBuf::from("."))
                .join(".perry-trace")
                .join("llvm");
            let _ = std::fs::create_dir_all(&dir);
            std::env::set_var("PERRY_SAVE_LL", &dir);
            // Deliberately NOT `PERRY_LLVM_KEEP_IR` (#11495). `PERRY_SAVE_LL`
            // alone writes every module's `.ll` here, which is the whole
            // documented contract. KEEP_IR additionally parks a marked-keep
            // scratch dir and a native-reps JSON in `$TMPDIR` per module,
            // which the stale reaper must never touch, so every traced
            // compile (the gc-root-dominance corpus runs hundreds) leaked
            // them for good. Set KEEP_IR yourself when you want those.
            // The per-module object cache short-circuits codegen for unchanged
            // modules — which means `emit_module` (and thus the .ll write)
            // never runs and the trace dir comes up empty. Force a full
            // recompile for this build, exactly like --verify-native-regions.
            std::env::set_var("PERRY_NO_CACHE", "1");
            if matches!(format, OutputFormat::Text) {
                println!("[trace] LLVM IR → {}", dir.display());
            }
        }
    }

    // `--opt-report` (#6952): promote to the env var the codegen collectors
    // read, single-threaded before rayon spawns the module workers — the same
    // discipline as `--debug-symbols` and `--trace llvm` above. `PERRY_NO_CACHE`
    // goes with it because the per-module object cache short-circuits codegen
    // for unchanged modules, and a skipped `compile_module` records nothing:
    // the report would come up empty on the second run of an unchanged file.
    // The flag is deliberately NOT part of the object-cache key — it changes
    // no emitted byte, it only forces codegen to actually run.
    let opt_report_format =
        args.opt_report
            .or_else(|| match std::env::var("PERRY_OPT_REPORT").as_deref() {
                Ok("json") => Some(OptReportFormat::Json),
                Ok("1") | Ok("text") => Some(OptReportFormat::Text),
                _ => None,
            });
    if let Some(fmt) = opt_report_format {
        std::env::set_var(
            "PERRY_OPT_REPORT",
            match fmt {
                OptReportFormat::Json => "json",
                OptReportFormat::Text => "text",
            },
        );
        std::env::set_var("PERRY_NO_CACHE", "1");
    }

    // Native-stack GC root-pressure report. Like `--opt-report`, this is
    // observational and must be enabled before rayon starts module codegen.
    // Cache reuse is disabled because cached objects bypass the lowering that
    // records each function.
    //
    // `PERRY_STATEPOINT_REPORT` is written here and read by the rayon module
    // workers; it is NOT a user-facing knob. It used to be accepted from the
    // environment as a second spelling of `--statepoint-report`, which made it
    // a fifth GC env knob with no CI arm — deleted under CLAUDE.md's kill
    // policy (#7314 review item), leaving the flag as the single entry point.
    // `--opt-report` keeps its env spelling because that one is not a GC knob.
    let statepoint_report_format = args.statepoint_report;
    // Written unconditionally — set when the flag is present, REMOVED when it is
    // not. Two reasons, both found in review of #7322:
    //
    // 1. `perry dev` reuses the process, so leaving a previous build's value in
    //    place made the flag sticky: one `--statepoint-report` run turned it on
    //    for every later compile in that process.
    // 2. `statepoint_report::enabled()` reads this variable, so a value inherited
    //    from the user's environment would switch reporting on without the flag —
    //    i.e. the env spelling would still be a knob, which is exactly what the
    //    kill-policy deletion was supposed to end. Clearing it makes the flag the
    //    only entry point in fact and not merely by convention.
    match statepoint_report_format {
        Some(fmt) => {
            std::env::set_var(
                "PERRY_STATEPOINT_REPORT",
                match fmt {
                    StatepointReportFormat::Json => "json",
                    StatepointReportFormat::Text => "text",
                },
            );
            std::env::set_var("PERRY_NO_CACHE", "1");
            // `perry dev` reuses the process; discard records from its previous
            // build before starting this one.
            let _ = perry_codegen::statepoint_report::take_records();
        }
        None => std::env::remove_var("PERRY_STATEPOINT_REPORT"),
    }

    // Canonicalize the input path first so its `.parent()` is an absolute directory.
    // Without this, a bare filename like `perry demo.ts` produced `Path::new("").parent()`
    // → fallback `"."`, and the walk-up loops below (package.json + perry.toml discovery)
    // immediately terminated because `PathBuf::from(".").pop()` returns false. That meant
    // perry.compilePackages / perry.packageAliases declared in a parent package.json were
    // silently ignored unless the user invoked perry from the directory containing it (#260).
    let project_root = args
        .input
        .canonicalize()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from))
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."));

    let mut ctx = CompilationContext::new(project_root.clone());
    ctx.macro_import_stack = args.macro_import_stack.clone();
    ctx.bun_platform = args.platform == JavaScriptPlatform::Bun;
    // #10281: the package `exports` / `imports` resolvers rank `bun` above
    // `node` for this target, so a package shipping both entries resolves the
    // one the bun binary would run.
    resolve::subpath_imports::set_bun_platform(ctx.bun_platform);
    ctx.cache_root = object_cache_project_root(&args.input, &project_root);
    ctx.bunfs_root = match args.bunfs_root.as_deref() {
        Some(root) => {
            let canonical = root.canonicalize().map_err(|error| {
                anyhow::anyhow!(
                    "failed to resolve --bunfs-root `{}`: {}",
                    root.display(),
                    error
                )
            })?;
            if !canonical.is_dir() {
                anyhow::bail!(
                    "invalid --bunfs-root `{}`: expected an extracted root directory",
                    root.display()
                );
            }
            Some(canonical)
        }
        None => None,
    };
    let bunfs_text_modules = embed::bunfs_text_modules(ctx.bunfs_root.as_deref())?;
    let explain_lowering = if args.explain_lowering {
        Some(lowering_report::ExplainLoweringRun::prepare(
            &ctx.cache_root,
        )?)
    } else {
        None
    };
    // Resolve the on-disk cache directory ONCE, here, before any cache
    // consumer runs. Precedence: `--cache-dir` → `PERRY_CACHE_DIR` →
    // perry.toml `[perry] cacheDir` → package.json `perry.cacheDir` →
    // default `<cache_root>/node_modules/.cache/perry` (the find-cache-dir
    // convention). `cache_dir_override` reads the env + perry.toml +
    // package.json half; the CLI flag wins over all three. Relative
    // overrides resolve against `cache_root`. Computed here because the
    // build-cache probe below runs before
    // `host_config::apply_pkg_and_toml_config`, so the build cache must
    // already know the dir. host_config re-resolves `ctx.cache_dir` to the
    // same value when it parses the config alongside its sibling `perry.*`
    // fields — that pass owns the canonical read.
    let cache_dir_override = args
        .cache_dir
        .clone()
        .or_else(|| object_cache::cache_dir_override(&ctx.cache_root));
    ctx.cache_dir = object_cache::resolve_cache_dir(&ctx.cache_root, cache_dir_override.as_deref());
    // #5247 / #7036: ask `collect_modules` to retain the CJS wrapper source
    // mapping whenever a later consumer needs original-source line numbers.
    // Text opt reports use the mapping for declaration snippets but do not
    // otherwise enable debug locations or symbols.
    ctx.debug_symbols = args.debug_symbols
        || opt_report_format == Some(OptReportFormat::Text)
        || perry_codegen::fallback_diag::enabled();

    ctx.expression_defines = super::defines::load(&project_root, &args.define)?;
    ctx.parsed_defines = perry_parser::defines::Defines::parse(&ctx.expression_defines)?;
    let build_cache_probe =
        BuildCacheProbe::new(&args, &project_root, &ctx.cache_root, &ctx.cache_dir);
    let build_cache_stats = build_cache_probe.probe();
    if build_cache_stats.hit {
        if let OutputFormat::Json = format {
            build_cache_probe.print_json_hit(&build_cache_stats)?;
        } else if verbose > 0 {
            println!("Build cache hit: {}", build_cache_stats.reason);
        }
        return Ok(build_cache_probe.compile_result_for_hit());
    }

    match format {
        OutputFormat::Text => println!("Collecting modules..."),
        OutputFormat::Json => {}
    }

    // Tier 2.x: package.json + perry.toml + i18n + google_auth config
    // loading lifted into compile/host_config.rs::apply_pkg_and_toml_config.
    let (i18n_config, i18n_translations) =
        apply_pkg_and_toml_config(&args, &project_root, &mut ctx, format)?;
    ctx.solid_client = ctx.solid_jsx.runtime_for(&args.input)?.is_some();

    // #1680 (Phase 2 of #1677): run host-declared build-time codegen steps
    // (e.g. `ajv/standalone`, `prisma generate`) before module collection so
    // the eval-free generated output is on disk for the normal compile path.
    let skip_codegen = args.no_codegen || codegen_steps::skip_from_env();
    codegen_steps::run_codegen_steps(&ctx, skip_codegen, format)?;

    // Reproduce bundler-injected file-map modules (for example OpenCode's
    // `opencode-web-ui.gen.ts`) after upstream preparation has populated the
    // asset directory and before the import graph is resolved.
    asset_modules::generate(&args.asset_module, &mut ctx, format)?;
    module_aliases::register(&args.module_alias, &mut ctx)?;

    // #1681 (Phase 3 of #1677): self-hosted build-time `precompile(...)`.
    // If this is the capture subprocess, enter capture mode; otherwise, when
    // the entry uses `precompile(`, compile+run it via Perry itself (no node,
    // no V8) to evaluate the codegen at build time and install the captured
    // generated sources for the main compile below.
    precompile_capture::prepare_precompile(&args, &mut ctx, format)?;

    maybe_init_type_checker(&args, &project_root, format, &mut ctx)?;

    let mut visited = HashSet::new();
    let mut next_class_id: perry_hir::ClassId = 1; // Start at 1, 0 is reserved for "no parent"
    let skip_transforms = args
        .target
        .as_deref()
        .is_some_and(|t| WEB_TARGET_NAMES.contains(&t));
    let progress = VerboseProgress::new(format, verbose);

    // Issue #444: canonicalize the user's entry path once so collect_modules
    // can compare every module's canonical path against it and set
    // `is_entry_module=true` only on the actual entry (driving
    // `import.meta.main`). Failures fall through silently — collect_modules
    // canonicalizes again and would surface any IO error there.
    if ctx.entry_canonical.is_none() {
        if let Ok(c) = args.input.canonicalize() {
            ctx.entry_canonical = Some(c);
        }
    }

    // The sources this walk prepares feed the second walk
    // (`rerun_collect_with_class_field_types`), which drops them.
    let mut prepared_sources = collect_modules::PreparedSources::default();
    collect_modules::collect_modules_with_sources(
        &args.input,
        &mut ctx,
        &mut visited,
        format,
        args.target.as_deref(),
        &mut next_class_id,
        skip_transforms,
        &progress,
        parse_cache.as_deref_mut(),
        collect_modules::WalkSources::Keep(&mut prepared_sources),
    )?;

    // Bundle extensions if --bundle-extensions specified
    let bundled_extensions: Vec<(PathBuf, String)> =
        if let Some(ext_dir) = args.bundle_extensions.clone() {
            bundle_extensions_into_ctx(
                &ext_dir,
                &args,
                &mut ctx,
                &mut visited,
                &mut next_class_id,
                skip_transforms,
                &progress,
                parse_cache.as_deref_mut(),
                format,
                &mut prepared_sources,
            )?
        } else {
            Vec::new()
        };

    // Declared addons can be reached by computed loaders, with no literal
    // graph edge. Admit them before settling the lowering census as well.
    collect_modules::collect_declared_addons(&mut ctx, args.target.as_deref())?;

    rerun_collect_with_class_field_types(
        &args,
        &mut ctx,
        &mut visited,
        &mut next_class_id,
        skip_transforms,
        &progress,
        parse_cache.as_deref_mut(),
        format,
        prepared_sources,
    )?;

    if let Some(cache) = parse_cache.as_deref_mut() {
        cache.finish_lowering();
    }

    super::lowered_program::settle(&mut ctx)?;
    // Select from the surviving HIR, never from the wrapper's discarded
    // dynamic loader. In particular a dead createRequire import cannot
    // select URL/dgram, or contribute opaque keys to streams selection.
    collect_modules::feature_detect::detect_program_optional_feature_usage(&mut ctx);

    collect_modules::collect_declared_addons(&mut ctx, args.target.as_deref())?;
    // The lowering and the closed-world bit above saw every open addon; one
    // first admitted here would be linked against a census that missed it.
    anyhow::ensure!(
        !admit_open_native_addons(&mut ctx),
        "an open Node-API addon was admitted after the program's dynamic-code census"
    );

    // "Just works" transparency (#466 follow-up): when perry auto-preferred a
    // bundled PARTIAL well-known binding over a `node_modules/<pkg>` copy the
    // user actually installed, say so once per package. The build still
    // succeeds (this is the zero-config path); the note points at the escape
    // hatch for anyone who needs the full npm surface.
    if matches!(format, OutputFormat::Text) && !ctx.partial_binding_autoprefers.is_empty() {
        for pkg in &ctx.partial_binding_autoprefers {
            let krate = self::well_known::lookup_well_known(pkg)
                .map(|b| b.krate.clone())
                .unwrap_or_else(|| format!("perry-ext-{pkg}"));
            eprintln!(
                "  note: serving `{pkg}` from the bundled native binding `{krate}` \
                 (a partial drop-in), ignoring your installed `node_modules/{pkg}`. \
                 Add `{pkg}` to `perry.compilePackages` to AOT-compile the real JS instead."
            );
        }
    }
    // A `perry.nativeAddons` grant for a package Perry implements natively has
    // nothing to grant: every loader of that specifier gets the native module,
    // so the package's own files and its Node-API addon are never reached.
    if matches!(format, OutputFormat::Text) {
        for pkg in &ctx.native_addon_packages {
            if perry_hir::is_native_module_specifier(pkg) && !ctx.compile_packages.contains(pkg) {
                eprintln!(
                    "  note: `perry.nativeAddons` lists `{pkg}`, which Perry implements \
                     natively; the entry has no effect. Add `{pkg}` to \
                     `perry.compilePackages` to compile the package and host its Node-API \
                     addon instead."
                );
            }
        }
    }

    collect_modules::reexport_prune::finish(&mut ctx);
    run_post_collect_preflight(&args, &mut ctx, format)?;
    // Every module of the program is lowered and named (the preflight
    // re-derives names from the final project root): give modules whose
    // sanitized names collide distinct symbol prefixes before any prefix is
    // derived.
    module_prefixes::disambiguate(&mut ctx)?;
    if std::env::var("PERRY_COLLECT_ONLY").ok().as_deref() == Some("1") {
        collect_modules::reexport_prune::write_graph(&mut ctx, &args.input.canonicalize()?)?;
        return Ok(CompileResult {
            output_path: ctx.cache_dir.join("audit.json"),
            target: "module-graph".into(),
            bundle_id: None,
            is_dylib: false,
            codegen_cache_stats: None,
            link_cache_stats: None,
            build_cache_stats: None,
        });
    }

    if let Some(result) = tiny_program::try_compile(&args, &ctx, format, verbose)? {
        return Ok(result);
    }

    // #2309: tree-shake the final module graph — prune unreachable
    // node_modules modules and re-raise any deferred refusal that survives.
    // No-op unless tree-shaking is enabled (byte-identical to pre-#2309).
    // The compile's one activation pass (dynamic reach runs it) and its roots
    // go to the facts (`perry_wpfacts::Activation`).
    let (activation, activation_roots) = {
        let entry_canonical = ctx.entry_canonical.clone().unwrap_or_else(|| {
            args.input
                .canonicalize()
                .unwrap_or_else(|_| args.input.clone())
        });
        reachability::tree_shake(&mut ctx, &entry_canonical)?;
        // DCE layer 2: modules only unreachable `import()` sites load.
        let mut roots = vec![entry_canonical.clone()];
        roots.extend(
            super::program_facts::module_roots(&ctx)
                .into_iter()
                .map(PathBuf::from),
        );
        if let Some(ext_dir) = &args.bundle_extensions {
            for (entry_path, _) in super::resolve::discover_extension_entries(ext_dir)? {
                roots.push(entry_path.canonicalize().unwrap_or(entry_path));
            }
        }
        let activation = super::dynamic_reach::prune(&mut ctx, &roots)?;
        (activation, roots)
    };

    // --- Web/WASM target: emit WASM binary + JS runtime bridge ---
    if args
        .target
        .as_deref()
        .is_some_and(|t| WEB_TARGET_NAMES.contains(&t))
    {
        #[cfg(feature = "backend-wasm")]
        {
            return compile_for_wasm(&ctx, &args, format);
        }
        #[cfg(not(feature = "backend-wasm"))]
        {
            anyhow::bail!(backend_disabled_msg(
                args.target.as_deref().unwrap_or("wasm"),
                "backend-wasm",
            ));
        }
    }

    // --- Widget targets: emit platform-specific source + optional native provider ---
    if args
        .target
        .as_deref()
        .is_some_and(|t| IOS_WIDGET_TARGET_NAMES.contains(&t))
    {
        #[cfg(feature = "backend-swiftui")]
        {
            return compile_for_ios_widget(&ctx, &args, format);
        }
        #[cfg(not(feature = "backend-swiftui"))]
        {
            anyhow::bail!(backend_disabled_msg("ios-widget", "backend-swiftui"));
        }
    }
    if args
        .target
        .as_deref()
        .is_some_and(|t| WATCHOS_WIDGET_TARGET_NAMES.contains(&t))
    {
        #[cfg(feature = "backend-swiftui")]
        {
            return compile_for_watchos_widget(&ctx, &args, format);
        }
        #[cfg(not(feature = "backend-swiftui"))]
        {
            anyhow::bail!(backend_disabled_msg("watchos-widget", "backend-swiftui"));
        }
    }
    if args
        .target
        .as_deref()
        .is_some_and(|t| ANDROID_WIDGET_TARGET_NAMES.contains(&t))
    {
        #[cfg(feature = "backend-glance")]
        {
            return compile_for_android_widget(&ctx, &args, format);
        }
        #[cfg(not(feature = "backend-glance"))]
        {
            anyhow::bail!(backend_disabled_msg("android-widget", "backend-glance"));
        }
    }
    if args
        .target
        .as_deref()
        .is_some_and(|t| WEAROS_TILE_TARGET_NAMES.contains(&t))
    {
        #[cfg(feature = "backend-wear-tiles")]
        {
            return compile_for_wearos_tile(&ctx, &args, format);
        }
        #[cfg(not(feature = "backend-wear-tiles"))]
        {
            anyhow::bail!(backend_disabled_msg("wearos-tile", "backend-wear-tiles"));
        }
    }

    run_native_instance_fixups(&mut ctx);
    #[cfg(feature = "backend-arkts")]
    harvest_harmonyos_index_ets(&args, &mut ctx, format);

    let i18n_table = apply_i18n_pass(&mut ctx, i18n_config.as_ref(), &i18n_translations, format);

    // Module-level const literals fold into their reads only now, after the
    // whole transform phase: every cross-module harvest has been taken from
    // the unfolded bodies, so no inlining decision moves, while the typed-ABI
    // clone rules and the lowering see the literal (a one-line predicate
    // comparing against an `export const` earns its typed clone). This runs
    // before the HIR trace and before the object-cache fingerprint, so both
    // describe exactly what codegen consumes.
    for hir_module in ctx.native_modules.values_mut() {
        perry_transform::module_const_fold::run(hir_module);
    }

    // #9843: the segment-view for-of matcher's hit counter, taken here for
    // the same reason the HIR trace is taken here — this is the last point
    // before codegen, so the statements scanned are exactly the statements
    // codegen consumes. Running it at this point (rather than only inside
    // `collect_type_facts` on a rayon worker) is what makes "does the tier
    // fire on the real bundle?" answerable in HIR-lowering time instead of a
    // full LLVM build. Gated on `PERRY_SEGVIEW_DIAG`; costs nothing otherwise.
    // #9843: the segment-view lowering. Default OFF (`PERRY_SEGVIEW=1`) because
    // the runtime's view entry points do not exist yet, so an on-by-default
    // rewrite would emit calls that fail to link. Runs here, at the same point
    // as the counter and the HIR trace, so what it rewrites is exactly what
    // codegen consumes.
    if perry_codegen::segview_lowering_enabled() {
        for hir_module in ctx.native_modules.values_mut() {
            perry_codegen::segview_rewrite_module(hir_module);
        }
    }

    if perry_codegen::segview_diag_enabled() {
        let mut diag = perry_codegen::SegViewDiag::default();
        for (path, hir_module) in &ctx.native_modules {
            diag.scan_module(&path.display().to_string(), hir_module);
        }
        diag.report();
    }

    if trace_hir {
        dump_hir_for_debug(&ctx, args.focus.as_deref());
    }

    write_i18n_key_registry(&ctx, i18n_table.as_ref());

    match format {
        OutputFormat::Text => println!("Generating code..."),
        OutputFormat::Json => {}
    }

    let mut obj_paths = Vec::new();
    let mut obj_cleanup_paths = Vec::new();

    // Get canonical path of entry module
    let entry_path = args
        .input
        .canonicalize()
        .unwrap_or_else(|_| args.input.clone());

    classify_eager_modules(&mut ctx, &entry_path);
    let deferred_paths: Vec<PathBuf> = ctx.native_modules.keys().cloned().collect();
    let mut deferred_readiness = std::collections::HashMap::new();
    for path in deferred_paths {
        let requested = super::init_order::direct_requested_module_dependencies(&mut ctx, &path)
            .into_iter()
            .filter_map(|p| {
                ctx.native_modules
                    .get(&p)
                    .map(|m| perry_codegen::symbol_names::module_prefix(&m.name))
            })
            .collect::<Vec<_>>();
        deferred_readiness.insert(path.clone(), requested);
    }

    let sanitize_name = perry_codegen::symbol_names::module_prefix;

    // #10399: whole-program Worker detection, before ANY module codegen runs.
    //
    // A `worker_threads` worker is a real OS thread sharing this address
    // space, but Node and bun give each worker its own copy of the module
    // graph. Perry's module-init once-guard and module-global slots are
    // process-wide by default, so without this a worker skips init entirely
    // (the main thread already set the flag) and then reads objects owned by
    // the main thread's thread-local arena. Setting this makes codegen emit
    // those globals thread-local so each thread instantiates its own graph.
    //
    // Conservative on purpose: any `new Worker(...)` site counts, resolved or
    // not, and so does a worker entry named only by a URL literal (a program
    // that starts its Workers through the namespace value has no `new Worker`
    // site at all). CommonJS and namespace constructors can lower to
    // NewDynamic instead, so any worker_threads use must count too. Programs
    // without worker_threads use keep process-wide globals.
    let program_has_worker = ctx.uses_worker_threads
        || !ctx.worker_url_entries.is_empty()
        || ctx.native_modules.values().any(|hir_module| {
            let mut found = false;
            perry_hir::for_each_worker_new(hir_module, &mut |_expr| {
                found = true;
            });
            found
        });
    // Immutable module-global leaves (perry-codegen codegen/global_transfer.rs)
    // must be published by producer modules that never launch an agent
    // themselves, so the decision is whole-program, like the Worker flag.
    let program_has_thread_agents = ctx.native_modules.values().any(|module| {
        let mut found = false;
        perry_hir::for_each_module_expr(module, &mut |expr| {
            if matches!(expr, perry_hir::Expr::NativeMethodCall { module, method, .. }
                if module == "perry/thread"
                    && matches!(method.as_str(), "spawn" | "parallelMap" | "parallelFilter"))
            {
                found = true;
            }
        });
        found
    });
    let thread_literal_module_prefixes: Vec<String> = if program_has_thread_agents {
        let mut prefixes: Vec<_> = ctx
            .native_modules
            .values()
            .map(|module| sanitize_name(&module.name))
            .collect();
        // Match prepare_module's actual entry path and codegen's sanitized
        // HIR identity. Entry need not sort first, and may have no launches.
        let owner = ctx
            .native_modules
            .get(&entry_path)
            .map(|module| sanitize_name(&module.name))
            .ok_or_else(|| anyhow!("thread literal callback entry is not a native module"))?;
        prefixes.sort();
        prefixes.dedup();
        prefixes.retain(|prefix| prefix != &owner);
        prefixes.insert(0, owner);
        prefixes
    } else {
        Vec::new()
    };
    // Object model step 3: prototype slots written once are constants.
    let proto_census = super::foreign_native_census::census(&ctx).into_owned();
    super::foreign_native_census::report(&proto_census);
    perry_codegen::set_program_proto_census(Some(proto_census));
    // Object model §3.6: the program's export facts (constant keys, literal
    // keys) that prototype images in importing modules read.
    {
        let modules: Vec<(String, &perry_hir::Module)> = ctx
            .native_modules
            .iter()
            .map(|(path, hir)| (path.to_string_lossy().to_string(), hir))
            .collect();
        perry_codegen::set_program_proto_exports(Some(perry_codegen::program_proto_exports(
            &modules,
        )));
    }
    // A class field whose computed key names a string constant is that named
    // field (one key list for every consumer of class keys).
    for hir_module in ctx.native_modules.values_mut() {
        perry_codegen::name_computed_class_fields(hir_module);
    }
    // #11394: every method name the program writes onto a builtin prototype;
    // codegen routes those calls through a lookup-first runtime entry.
    for site in &ctx.patched_builtins.dynamic_code_reach.sites {
        eprintln!("perry: dynamic code {site}: builtin prototype/namespace members are treated as replaceable (each direct site tests its holder's shadow bit), and the whole-program field facts are guarded by the runtime's interpreted-prototype-write word");
    }
    perry_codegen::set_program_patched_proto_methods(perry_hir::patched_prototype_methods(
        &ctx.patched_builtins,
    ));
    // The compile's one routing decision: codegen emits a wrapper's install
    // hook and calls only for modules it routes to that wrapper, exactly the
    // wrappers the linker links. A module it leaves without any provider is a
    // compile error, not a call that fails at run time.
    optimized_libs::check_native_providers(&ctx)?;
    perry_codegen::set_program_native_routing(ctx.native_routing.clone());
    if program_has_worker && verbose > 0 {
        eprintln!(
            "  #10399: program constructs a worker_threads Worker — \
             module-init guards and module-global slots are thread-local"
        );
    }

    let non_entry_module_names: Vec<String> =
        topo_sort_non_entry_modules(&ctx, &entry_path, format, verbose);
    // #10428/#10429: every program module the routing decision serves from a
    // wrapper with an install hook (net, http/https/http2 normally; only net
    // with PERRY_DISABLE_WELL_KNOWN=1) gets that hook called from the entry
    // prologue, so the wrapper's export dispatcher is live for module objects
    // the runtime creates itself (a CommonJS `require('net')` goes through
    // `createRequire`, not codegen). A `tls` import counts as `net`
    // (`well_known_iteration_set`): `tls.connect` is perry-ext-net's.
    // A `child_process` import links perry-ext-net without calling its hook
    // here: the runtime installs it at the first pipe socket.
    let program_modules = optimized_libs::program_module_set(&ctx);
    let mut native_provider_installs: Vec<String> = ctx
        .native_routing
        .wrapper_install_hooks(program_modules.iter().map(String::as_str));
    // `net`'s hook is `node:net` alone; a program that reaches TLS also
    // registers perry-ext-net's `tls.connect` and its sockets' TLS members,
    // so a net-only program links no TLS.
    if native_provider_installs
        .iter()
        .any(|hook| hook == "js_ext_net_nm_install")
        && optimized_libs::reaches_tls(&ctx)
    {
        native_provider_installs.push("js_ext_net_tls_install".to_string());
    }
    // A program that names `dns` arms the router for the lookup/resolve
    // exports a CommonJS `require('node:dns')` reaches through the dynamic
    // native module dispatch (`js_dns_install_exports`); one that does not
    // keeps those FFIs, and the host resolver behind them, out of the link.
    if ctx.uses_dns {
        native_provider_installs.push("js_dns_install_exports".to_string());
    }
    // #11616: only the direct `process.getBuiltinModule(id)` call reaches the
    // devirt entry that arms the install-all hooks. Reached any other way — a
    // `const proc = process` alias, `process?.getBuiltinModule?.(id)` — the
    // returned module's methods had no dispatch and all returned undefined.
    // The feature scan sees every spelling, so arm the hooks up front.
    if !ctx.uses_get_builtin_module
        && (ctx.uses_dynamic_native_constants
            || ctx.native_addons_reach(perry_runtime_manifest::NodeApiReach::World))
    {
        native_provider_installs.push("js_nm_install_all_constants".to_string());
    }
    if ctx.uses_get_builtin_module {
        native_provider_installs.push("js_nm_enable_install_all".to_string());
        native_provider_installs.push("js_node_submod_enable_install_all".to_string());
    }

    // Build a map of all exported enums from all modules (owned data, no borrows)
    // Key: (resolved_path, enum_name) -> Vec<(member_name, EnumValue)>
    let mut exported_enums: BTreeMap<(String, String), Vec<(String, perry_hir::EnumValue)>> =
        BTreeMap::new();
    for (path, hir_module) in &ctx.native_modules {
        let path_str = path.to_string_lossy().to_string();
        for en in &hir_module.enums {
            if en.is_exported {
                let members: Vec<(String, perry_hir::EnumValue)> = en
                    .members
                    .iter()
                    .map(|m| (m.name.clone(), m.value.clone()))
                    .collect();
                exported_enums.insert((path_str.clone(), en.name.clone()), members);
            }
        }
    }

    // Producer-authored proven-`this` capabilities. Key by the concrete HIR
    // class object, just like `class_canonical_path`: re-export aliases point
    // at the same definition and therefore publish the same clone set. This
    // runs before parallel codegen so consumers never infer capabilities from
    // their own (necessarily body-less) imported stubs.
    let mut class_proven_this_methods: std::collections::HashMap<usize, Vec<String>> =
        std::collections::HashMap::new();
    let mut class_proven_this_tower_methods: std::collections::HashMap<usize, Vec<String>> =
        std::collections::HashMap::new();
    for hir_module in ctx.native_modules.values() {
        let (by_name, tower_by_name) =
            perry_codegen::exported_proven_this_method_capabilities(hir_module);
        for class in &hir_module.classes {
            if let Some(methods) = by_name.get(&class.name) {
                class_proven_this_methods
                    .insert(class as *const perry_hir::Class as usize, methods.clone());
            }
            if let Some(methods) = tower_by_name.get(&class.name) {
                class_proven_this_tower_methods
                    .insert(class as *const perry_hir::Class as usize, methods.clone());
            }
        }
    }

    // Immutable object-literal method capabilities are keyed exactly like the
    // other producer facts below. Import resolution later follows barrels to
    // this defining path/name before installing a consumer-local binding.
    let mut exported_object_literals: BTreeMap<
        (String, String),
        perry_codegen::ExportedObjectLiteralCapability,
    > = BTreeMap::new();
    let mut object_literal_writes = BTreeMap::new();
    for (path, hir_module) in &ctx.native_modules {
        let path_str = path.to_string_lossy().to_string();
        let (capabilities, writes) =
            perry_codegen::exported_object_literal_method_facts(hir_module);
        object_literal_writes.insert(path.clone(), writes);
        for (export_name, capability) in capabilities {
            exported_object_literals.insert((path_str.clone(), export_name), capability);
        }
    }

    // Propagate enum re-exports: when module A has `export * from "./B"`,
    // all enums exported from B should also be accessible via A's path.
    loop {
        let mut new_enum_entries: Vec<((String, String), Vec<(String, perry_hir::EnumValue)>)> =
            Vec::new();
        for (path, hir_module) in &ctx.native_modules {
            let path_str = path.to_string_lossy().to_string();
            for export in &hir_module.exports {
                let source_str = match export {
                    perry_hir::Export::ExportAll { source } => Some((source.as_str(), None)),
                    perry_hir::Export::ReExport {
                        source,
                        imported,
                        exported,
                    } => Some((
                        source.as_str(),
                        Some((imported.as_str(), exported.as_str())),
                    )),
                    _ => None,
                };
                if let Some((source, re_export_names)) = source_str {
                    if let Some((resolved_source, _)) =
                        resolve_import_with_context(source, path, &ctx)
                    {
                        let source_path_str = resolved_source.to_string_lossy().to_string();
                        for ((src_path, enum_name), members) in &exported_enums {
                            if src_path == &source_path_str {
                                let (propagate, exported_name) = match re_export_names {
                                    Some((imported, exported)) => {
                                        (enum_name == imported, exported.to_string())
                                    }
                                    None => (true, enum_name.clone()),
                                };
                                if propagate {
                                    let key = (path_str.clone(), exported_name);
                                    if !exported_enums.contains_key(&key) {
                                        new_enum_entries.push((key, members.clone()));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        if new_enum_entries.is_empty() {
            break;
        }
        for (key, members) in new_enum_entries {
            exported_enums.insert(key, members);
        }
    }

    // Fix imported enum references in all modules BEFORE building exported_classes
    // (exported_classes holds references into ctx.native_modules, so we need to do
    // the mutable fixup pass first)
    {
        let mut module_enums: BTreeMap<
            PathBuf,
            BTreeMap<String, Vec<(String, perry_hir::EnumValue)>>,
        > = BTreeMap::new();
        for (path, hir_module) in &ctx.native_modules {
            let mut imported_enums_for_module: BTreeMap<
                String,
                Vec<(String, perry_hir::EnumValue)>,
            > = BTreeMap::new();
            for import in &hir_module.imports {
                if import.module_kind != perry_hir::ModuleKind::NativeCompiled {
                    continue;
                }
                let resolved_path = match &import.resolved_path {
                    Some(p) => p.clone(),
                    None => continue,
                };
                for spec in &import.specifiers {
                    let (local_name, exported_name) = match spec {
                        perry_hir::ImportSpecifier::Named { imported, local } => {
                            (local.clone(), imported.clone())
                        }
                        perry_hir::ImportSpecifier::Default { local } => {
                            (local.clone(), local.clone())
                        }
                        perry_hir::ImportSpecifier::Namespace { .. } => continue,
                    };
                    let key = (resolved_path.clone(), exported_name.clone());
                    if let Some(members) = exported_enums.get(&key) {
                        imported_enums_for_module.insert(local_name, members.clone());
                    }
                }
            }
            if !imported_enums_for_module.is_empty() {
                module_enums.insert(path.clone(), imported_enums_for_module);
            }
        }
        for (path, imported_enums_for_module) in &module_enums {
            if let Some(hir_module) = ctx.native_modules.get_mut(path) {
                perry_hir::fix_imported_enums(hir_module, imported_enums_for_module);
            }
        }
        // #10421: an `E.Function` read reaches the `Function` constructor
        // unless `E` is an enum; the pre-scan deferred the imported ones.
        perry_hir::eval_classifier::resolve_enum_member_receivers(|path, local| {
            module_enums
                .get(std::path::Path::new(path))
                .is_some_and(|enums| enums.contains_key(local))
        });
    }

    // Resolve imported and generic type-alias references in every module's
    // type positions (`perry_hir::type_alias_resolve`). Per-module lowering
    // only settles a non-generic, same-module alias; `import type { EntityId }
    // from "../entity"` and `EntityId<T>` stayed `Named`/`Generic` and erased
    // the branded-primitive shape they spell. Exported aliases are keyed by
    // (defining path, exported name) and followed through barrels exactly like
    // the enum fix-up above, so a local binding resolves only to the alias its
    // import actually names. Alias bodies are closed against their own
    // module's scope before any consumer is rewritten.
    {
        let mut exported_aliases: BTreeMap<(String, String), perry_hir::AliasDef> = BTreeMap::new();
        for (path, hir_module) in &ctx.native_modules {
            let path_str = path.to_string_lossy().to_string();
            for alias in &hir_module.type_aliases {
                if alias.is_exported {
                    exported_aliases.insert(
                        (path_str.clone(), alias.name.clone()),
                        perry_hir::AliasDef {
                            params: alias.type_params.clone(),
                            ty: alias.ty.clone(),
                        },
                    );
                }
            }
        }
        loop {
            let mut new_entries: Vec<((String, String), perry_hir::AliasDef)> = Vec::new();
            for (path, hir_module) in &ctx.native_modules {
                let path_str = path.to_string_lossy().to_string();
                for export in &hir_module.exports {
                    let re_export = match export {
                        perry_hir::Export::ExportAll { source } => Some((source.as_str(), None)),
                        perry_hir::Export::ReExport {
                            source,
                            imported,
                            exported,
                        } => Some((
                            source.as_str(),
                            Some((imported.as_str(), exported.as_str())),
                        )),
                        _ => None,
                    };
                    let Some((source, names)) = re_export else {
                        continue;
                    };
                    let Some((resolved_source, _)) =
                        resolve_import_with_context(source, path, &ctx)
                    else {
                        continue;
                    };
                    let source_path_str = resolved_source.to_string_lossy().to_string();
                    for ((src_path, alias_name), def) in &exported_aliases {
                        if src_path != &source_path_str {
                            continue;
                        }
                        let (propagate, exported_name) = match names {
                            Some((imported, exported)) => {
                                (alias_name == imported, exported.to_string())
                            }
                            None => (true, alias_name.clone()),
                        };
                        if propagate {
                            let key = (path_str.clone(), exported_name);
                            if !exported_aliases.contains_key(&key)
                                && !new_entries.iter().any(|(k, _)| k == &key)
                            {
                                new_entries.push((key, def.clone()));
                            }
                        }
                    }
                }
            }
            if new_entries.is_empty() {
                break;
            }
            for (key, def) in new_entries {
                exported_aliases.insert(key, def);
            }
        }

        // Per-module scope tables: own declarations plus imported bindings.
        let mut tables: BTreeMap<PathBuf, perry_hir::AliasTable> = BTreeMap::new();
        for (path, hir_module) in &ctx.native_modules {
            let mut table = perry_hir::AliasTable::new();
            for alias in &hir_module.type_aliases {
                table.insert(
                    alias.name.clone(),
                    perry_hir::AliasDef {
                        params: alias.type_params.clone(),
                        ty: alias.ty.clone(),
                    },
                );
            }
            for import in &hir_module.imports {
                if import.module_kind != perry_hir::ModuleKind::NativeCompiled {
                    continue;
                }
                let Some(resolved_path) = &import.resolved_path else {
                    continue;
                };
                for spec in &import.specifiers {
                    let (local_name, exported_name) = match spec {
                        perry_hir::ImportSpecifier::Named { imported, local } => {
                            (local.clone(), imported.clone())
                        }
                        perry_hir::ImportSpecifier::Default { local } => {
                            (local.clone(), local.clone())
                        }
                        perry_hir::ImportSpecifier::Namespace { .. } => continue,
                    };
                    if let Some(def) = exported_aliases.get(&(resolved_path.clone(), exported_name))
                    {
                        table.entry(local_name).or_insert_with(|| def.clone());
                    }
                }
            }
            if !table.is_empty() {
                tables.insert(path.clone(), table);
            }
        }

        // Close alias bodies in their defining scope (`ComponentId<T>` spells
        // `EntityId<T, "component">`, which spells `number`), then refresh the
        // imported copies. Chains are short; the bound only guards a cycle.
        for _ in 0..8 {
            let mut changed = false;
            let mut closed: BTreeMap<(String, String), perry_hir::AliasDef> = BTreeMap::new();
            for (path, hir_module) in &ctx.native_modules {
                let Some(table) = tables.get(path) else {
                    continue;
                };
                let path_str = path.to_string_lossy().to_string();
                for alias in &hir_module.type_aliases {
                    let Some(def) = table.get(&alias.name) else {
                        continue;
                    };
                    let resolved = perry_hir::type_alias_resolve::resolve_type(&def.ty, table);
                    if resolved != def.ty {
                        changed = true;
                    }
                    closed.insert(
                        (path_str.clone(), alias.name.clone()),
                        perry_hir::AliasDef {
                            params: def.params.clone(),
                            ty: resolved,
                        },
                    );
                }
            }
            if !changed {
                break;
            }
            for (key, def) in &closed {
                if let Some(existing) = exported_aliases.get_mut(key) {
                    *existing = def.clone();
                }
            }
            // Re-exported copies share the defining alias's body.
            let mut by_body: Vec<((String, String), perry_hir::AliasDef)> = Vec::new();
            for (key, def) in &exported_aliases {
                for (ckey, cdef) in &closed {
                    if ckey != key && def.params == cdef.params && def.ty == cdef.ty {
                        by_body.push((key.clone(), cdef.clone()));
                    }
                }
            }
            for (key, def) in by_body {
                exported_aliases.insert(key, def);
            }
            for (path, hir_module) in &ctx.native_modules {
                let Some(table) = tables.get_mut(path) else {
                    continue;
                };
                let path_str = path.to_string_lossy().to_string();
                for alias in &hir_module.type_aliases {
                    if let Some(def) = closed.get(&(path_str.clone(), alias.name.clone())) {
                        table.insert(alias.name.clone(), def.clone());
                    }
                }
                for import in &hir_module.imports {
                    if import.module_kind != perry_hir::ModuleKind::NativeCompiled {
                        continue;
                    }
                    let Some(resolved_path) = &import.resolved_path else {
                        continue;
                    };
                    for spec in &import.specifiers {
                        let (local_name, exported_name) = match spec {
                            perry_hir::ImportSpecifier::Named { imported, local } => {
                                (local.clone(), imported.clone())
                            }
                            perry_hir::ImportSpecifier::Default { local } => {
                                (local.clone(), local.clone())
                            }
                            perry_hir::ImportSpecifier::Namespace { .. } => continue,
                        };
                        if let Some(def) =
                            exported_aliases.get(&(resolved_path.clone(), exported_name))
                        {
                            table.insert(local_name, def.clone());
                        }
                    }
                }
            }
        }

        for (path, table) in &tables {
            if let Some(hir_module) = ctx.native_modules.get_mut(path) {
                perry_hir::resolve_type_aliases_in_module(hir_module, table);
            }
        }
    }

    // fninfer (decision 140): inferred parameter types as guarded
    // annotations (`PERRY_FNINFER_APPLY`; off by default).
    super::fn_infer::apply(&mut ctx.native_modules);
    // Array births carry the layout of their named properties; codegen, and
    // every clone of the HIR it makes, reads it from the birth.
    for hir_module in ctx.native_modules.values_mut() {
        perry_codegen::assign_birth_layouts(hir_module);
    }
    // Collect all non-generic type aliases from all modules.
    // These are passed to each module's compiler so type_to_abi can resolve
    // Named("BlockTag") -> Union([...]) for correct ABI types in function signatures.
    let mut all_type_aliases: std::collections::BTreeMap<String, perry_hir::types::Type> =
        std::collections::BTreeMap::new();
    for hir_module in ctx.native_modules.values() {
        for ta in &hir_module.type_aliases {
            if ta.type_params.is_empty() {
                all_type_aliases.insert(ta.name.clone(), ta.ty.clone());
            }
        }
    }
    // One map for the program, shared by every module's options: all modules'
    // options are prepared before codegen starts, so a copy per module held
    // the whole program's aliases once per module.
    let all_type_aliases: std::sync::Arc<
        std::collections::HashMap<String, perry_hir::types::Type>,
    > = std::sync::Arc::new(all_type_aliases.into_iter().collect());

    // The HIR is final here: from the next loop on, `exported_classes` borrows
    // it until codegen. Retained function source no execution can read is
    // dropped now, before the object-cache key hashes each module's HIR (its
    // text is part of it).
    let source_need_started = Instant::now();
    let need = super::source_need::compute(&ctx, args.output_type != "executable");
    let dropped_source = super::source_need::drop_unread_source(&mut ctx, &need);
    let source_need_seconds = source_need_started.elapsed().as_secs_f64();

    // wpfacts: the whole-program facts run here, over the final HIR (the
    // passes above are the last to change it; the class maps below borrow
    // it until codegen). MATHC1/MATHC2: each namespace pair of the facts
    // lowering then becomes the one arm its call site's verdict picks
    // (`perry_hir::namespace_pairs`), before any analysis below reads the
    // HIR: a proven call is the same HIR a build without the pair has, so
    // class layouts, births, constructor contracts, providers and module
    // options see what they see there.
    let program_facts = super::program_facts::run(
        &ctx.native_modules,
        super::program_facts::export_sources(&ctx),
        // The dyn-eval interpreter is installed (E14 possible): the same
        // condition that selects `perry-runtime/dyn-eval` for the installer.
        perry_hir::has_deferred_dynamic_code_sites()
            || ctx.native_module_imports.contains("vm")
            || ctx.uses_data_url_dynamic_import,
        // A computed data-URL import (interpreted at no site of the model;
        // every other source site runs where its body runs, DECISIONS 235).
        ctx.uses_data_url_dynamic_import,
        &ctx.patched_builtins.dynamic_code_reach,
        &ctx.cjs_wrap_debug_sources,
        activation_roots
            .iter()
            .map(|p| p.display().to_string())
            .collect(),
        &ctx.cache_dir,
        activation,
        super::program_facts::native_externs(
            ctx.native_libraries.iter().flat_map(|l| l.functions.iter()),
        ),
    );
    {
        let (index, methods) = super::program_facts::array_chain_facts(program_facts.as_deref());
        perry_codegen::set_program_array_chain_facts(index, methods);
        perry_codegen::set_program_shadow_writes(super::program_facts::shadow_writes(
            program_facts.as_deref(),
        ));
    }
    // NXETAG1: the program the facts describe has `| 0` on every write of a
    // TRUNC-ONLY local (`program_facts::trunc_locals`).
    for (path, module) in ctx.native_modules.iter_mut() {
        let locals = super::program_facts::trunc_locals(&program_facts, path);
        perry_hir::trunc_writes::wrap_trunc_writes(module, &locals);
    }
    // The optional-feature scan read each pair as its intrinsic arm
    // (`feature_detect::detect_program_optional_feature_usage`); a module
    // whose pick keeps a generic call, or whose pairs stay for codegen, is
    // scanned again so its generic calls select their features.
    let mut generic_kept = Vec::new();
    if ctx.patched_builtins.namespace_pairs_by_verdict() {
        for (path, module) in ctx.native_modules.iter_mut() {
            let proven = super::program_facts::namespace_pair_proven(&program_facts, path);
            let inactive = super::program_facts::namespace_pair_inactive(&program_facts, path);
            let aliases = super::program_facts::alias_intrinsic_calls(&program_facts, path);
            if perry_hir::namespace_pairs::pick_namespace_pair_arms(
                module, &proven, &inactive, &aliases,
            ) > 0
            {
                generic_kept.push(path.clone());
            }
        }
    } else if ctx.patched_builtins.namespace_pairs {
        generic_kept.extend(ctx.native_modules.keys().cloned());
    }
    collect_modules::feature_detect::detect_kept_generic_calls(&mut ctx, &generic_kept);

    // Build a map of all exported classes from all modules
    // Key: (resolved_path, class_name) -> Class reference
    let mut exported_classes: BTreeMap<(String, String), &perry_hir::Class> = BTreeMap::new();
    // Issue #489 followup: canonical defining path keyed by HIR class object
    // identity. The
    // re-export propagation loop below adds extra `(re_export_path,
    // class_name)` entries pointing at the same class, and the transitive
    // parent-class closure later picks `exported_classes`'s first BTreeMap
    // match by name — which is whichever path sorts earliest, often a
    // barrel `index.js` rather than the actual defining file. That gives
    // the imported parent class a `source_prefix` of the barrel, and the
    // codegen later emits dispatch references to
    // `perry_method_<barrel>__<Class>__<method>` while the source module
    // defines the symbol under `perry_method_<origin>__<Class>__<method>`
    // — undefined-symbol link error. Drizzle hits this:
    // `mysql-proxy/session.js` calls `.then` on a Promise; perry's name-
    // based dispatch picks `QueryPromise.then` from the transitive parent
    // closure (`MySqlPreparedQuery extends QueryPromise`), but the
    // canonical path is `query-promise.js`, not `index.js` which
    // re-exports it via `export *`.
    // Cached/parallel lowering can reuse a ClassId. An id/name key is still
    // ambiguous for platform siblings with identical class names (OpenTUI's
    // node/bun BoxRenderable variants), while the references stored in
    // `exported_classes` point directly into `native_modules` and therefore
    // have unambiguous addresses for this pipeline run.
    let mut class_canonical_path: std::collections::HashMap<usize, String> =
        std::collections::HashMap::new();
    for (path, hir_module) in &ctx.native_modules {
        let path_str = path.to_string_lossy().to_string();
        for class in &hir_module.classes {
            // A non-exported class can still escape through an exported
            // method/getter return type. Keep canonical provenance for every
            // class; only the public export lookup below remains export-gated.
            class_canonical_path
                .insert(class as *const perry_hir::Class as usize, path_str.clone());
            if class.is_exported {
                exported_classes.insert((path_str.clone(), class.name.clone()), class);
            }
        }
        // Issue #485: handle `export { Local as Exported }` for classes.
        // Without this, a module that declares `class Hono extends … {}` and
        // re-exports it via `export { Hono as HonoBase }` registers under
        // (path, "Hono") only — but the importer's lookup uses the imported
        // (alias) side: `(path, "HonoBase")`. The miss makes
        // `imported_classes` skip the entry entirely, so the importing module
        // gets no class metadata for HonoBase, no constructor symbol via
        // `imported_class_ctors`, and `super(...)` from a subclass (e.g. the
        // Hono class in hono.js extends HonoBase) silently no-ops — the
        // subclass's `app.fetch` / `app.get` / etc. arrow-class-field methods
        // are never installed onto `this`.
        for export in &hir_module.exports {
            if let perry_hir::Export::Named { local, exported } = export {
                if local == exported {
                    continue;
                }
                if let Some(class) = hir_module
                    .classes
                    .iter()
                    .find(|c| c.name == *local && c.is_exported)
                {
                    exported_classes
                        .entry((path_str.clone(), exported.clone()))
                        .or_insert(class);
                }
            }
        }
    }

    // Set of exported VARIABLES (not functions) — keyed by (module_path, name).
    // Used to distinguish variable getters from function references when an
    // ExternFuncRef appears as a value in an importing module.
    let mut exported_var_names: BTreeSet<(String, String)> = BTreeSet::new();
    // Build a map of all exported functions with their param counts from all modules
    let mut exported_func_param_counts: BTreeMap<(String, String), usize> = BTreeMap::new();
    // Issue #608 — parallel map: which exported functions have a trailing
    // `...rest` parameter. Cross-module call sites consult this to bundle
    // trailing args into a `js_array_alloc(n)` rest array before the call,
    // mirroring the same-module fast path that uses `func_signatures`'s
    // has_rest bit. Without this map, `import { sql } from "pkg"` followed
    // by `sql\`hello ${x}\`` (which the HIR desugars to `sql(stringsArr, x)`)
    // emits a 2-arg call whose callee reads `params` as the raw 2nd arg
    // instead of `[x]`. Sparse map (only `true` entries stored).
    let mut exported_func_has_rest: BTreeMap<(String, String), bool> = BTreeMap::new();
    // #1816: exported functions whose trailing param is the HIR-synthesized
    // `arguments` rest (a body that references `arguments`). These need the
    // cross-module call to bundle ALL passed args into that param (matching
    // `arguments.length` spec semantics), not just the trailing ones — distinct
    // from a real `...rest`. effect's `pipe`/`dual` are the load-bearing case.
    let mut exported_func_synthetic_arguments: BTreeSet<(String, String)> = BTreeSet::new();
    // Build a map of all exported functions with their return types from all modules
    let mut exported_func_return_types: BTreeMap<(String, String), perry_hir::types::Type> =
        BTreeMap::new();
    // #7170 R2: final-HIR return-shape facts for directly exported native
    // functions. Values are content-addressed anonymous-record class names;
    // keys use the declaring path + exported symbol name, exactly like the
    // function return-type metadata beside it. Import resolution later walks
    // aliases/re-exports to this origin key before installing a consumer fact.
    //
    // Harvest all modules before rayon starts codegen so the result is
    // independent of module compile order.
    let mut exported_return_shapes: BTreeMap<(String, String), &perry_hir::Class> = BTreeMap::new();
    // Set of exported functions that were declared `async` in their source module.
    // We track this separately because users routinely write `async function f() { ... }`
    // without an explicit `Promise<T>` annotation, in which case `func.return_type` is the
    // inner type or `Type::Any` and importers can't infer async-ness from the return type alone.
    let mut exported_async_funcs: BTreeSet<(String, String)> = BTreeSet::new();
    for (path, hir_module) in &ctx.native_modules {
        let path_str = path.to_string_lossy().to_string();
        for (export_name, class_name) in perry_codegen::module_exported_return_shapes(hir_module) {
            if let Some(class) = hir_module
                .classes
                .iter()
                .find(|class| class.name == class_name)
            {
                exported_return_shapes.insert((path_str.clone(), export_name), class);
            }
        }
        for func in &hir_module.functions {
            if func.is_exported {
                exported_func_param_counts
                    .insert((path_str.clone(), func.name.clone()), func.params.len());
                exported_func_return_types.insert(
                    (path_str.clone(), func.name.clone()),
                    func.return_type.clone(),
                );
                if func.is_async {
                    exported_async_funcs.insert((path_str.clone(), func.name.clone()));
                }
                if func.params.last().is_some_and(|p| p.is_rest) {
                    exported_func_has_rest.insert((path_str.clone(), func.name.clone()), true);
                }
                if func
                    .params
                    .last()
                    .is_some_and(|p| p.is_rest && p.name == "arguments")
                {
                    exported_func_synthetic_arguments.insert((path_str.clone(), func.name.clone()));
                }
            }
        }
        // Also register exported_functions aliases (e.g., "default" → actual function)
        // This handles `export default funcName` where the export name differs from the function name
        for (export_name, func_id) in &hir_module.exported_functions {
            if let Some(func) = hir_module.functions.iter().find(|f| f.id == *func_id) {
                let key = (path_str.clone(), export_name.clone());
                exported_func_param_counts
                    .entry(key.clone())
                    .or_insert(func.params.len());
                exported_func_return_types
                    .entry(key.clone())
                    .or_insert_with(|| func.return_type.clone());
                if func.is_async {
                    exported_async_funcs.insert(key.clone());
                }
                if func.params.last().is_some_and(|p| p.is_rest) {
                    exported_func_has_rest.entry(key.clone()).or_insert(true);
                }
                if func
                    .params
                    .last()
                    .is_some_and(|p| p.is_rest && p.name == "arguments")
                {
                    exported_func_synthetic_arguments.insert(key);
                }
            }
        }
        // Debug: print superstruct exports
        if path_str.contains("superstruct") {
            eprintln!(
                "[DEBUG] superstruct: {} functions ({} exported), {} exported_functions entries",
                hir_module.functions.len(),
                hir_module
                    .functions
                    .iter()
                    .filter(|f| f.is_exported)
                    .count(),
                hir_module.exported_functions.len()
            );
            for (name, _fid) in &hir_module.exported_functions {
                eprintln!("[DEBUG]   exported_function: {}", name);
            }
        }

        // Also scan init statements for exported closures (arrow functions assigned to const)
        // These are in exported_objects but not in functions, so they need param counts too
        let exported_set: std::collections::HashSet<&String> =
            hir_module.exported_objects.iter().collect();
        for stmt in perry_codegen::codegen::entry_outline::logical_entry_stmts(hir_module) {
            if let perry_hir::ir::Stmt::Let {
                name,
                init: Some(expr),
                ..
            } = stmt
            {
                if exported_set.contains(name) {
                    if let perry_hir::ir::Expr::Closure {
                        params,
                        return_type,
                        is_async,
                        ..
                    } = expr
                    {
                        exported_func_param_counts
                            .insert((path_str.clone(), name.clone()), params.len());
                        exported_func_return_types
                            .insert((path_str.clone(), name.clone()), return_type.clone());
                        if *is_async {
                            exported_async_funcs.insert((path_str.clone(), name.clone()));
                        }
                        if params.last().is_some_and(|p| p.is_rest) {
                            exported_func_has_rest.insert((path_str.clone(), name.clone()), true);
                        }
                    }
                }
            }
        }
    }

    // Populate exported_var_names: closures-assigned-to-const are in BOTH
    // `exported_objects` and `exported_func_param_counts`, but their
    // `perry_fn_<src>__<name>` symbol is a ZERO-arg getter (returns the
    // global closure pointer), not the function body — so at call sites
    // we still need to fetch the value via the getter and then closure-call.
    // The `is_function_alias` exclusion keeps `function foo(){}` decls out
    // (their perry_fn_<…> symbol IS the function body).
    for (path, hir_module) in &ctx.native_modules {
        let path_str = path.to_string_lossy().to_string();
        let is_function_decl: std::collections::HashSet<&String> = hir_module
            .functions
            .iter()
            .filter(|f| f.is_exported)
            .map(|f| &f.name)
            .collect();
        // Alias exports bound to DECLARED functions (`export const decodeSync =
        // decodeUnknownSync` / `export { impl as api }`) land in BOTH
        // `exported_objects` and `exported_functions` (HIR records the alias
        // with the origin FuncId, gated on `lookup_func`, so const-closures
        // never appear here). Their cross-module symbol resolves through
        // origin-name mapping to the FUNCTION BODY, not a var getter —
        // classifying them as vars made consumers 0-arg "getter"-call the
        // symbol, silently EXECUTING the function at import-read time
        // (Effect's `decodeSync` ran `decodeUnknownSync(undefined)` during
        // module init → "Cannot read properties of undefined (reading
        // 'checks')").
        let function_alias_names: std::collections::HashSet<&String> = hir_module
            .exported_functions
            .iter()
            .map(|(n, _)| n)
            .collect();
        for obj_name in &hir_module.exported_objects {
            if is_function_decl.contains(obj_name) || function_alias_names.contains(obj_name) {
                continue;
            }
            let key = (path_str.clone(), obj_name.clone());
            exported_var_names.insert(key);
        }

        // Named imports from native modules are runtime values, including when
        // this module only forwards them. They have no user `Let`, so they do
        // not appear in `exported_objects`; classify their public names as
        // getter-backed exports explicitly. Codegen emits the corresponding
        // native-cell getter from the HIR Import + Export pair.
        for export in &hir_module.exports {
            let perry_hir::Export::Named { local, exported } = export else {
                continue;
            };
            let is_named_native_import = hir_module.imports.iter().any(|import| {
                import.has_native_value_bindings()
                    && import.specifiers.iter().any(|specifier| {
                        matches!(
                            specifier,
                            perry_hir::ImportSpecifier::Named {
                                local: import_local,
                                ..
                            } if import_local == local
                        )
                    })
            });
            if is_named_native_import {
                exported_var_names.insert((path_str.clone(), exported.clone()));
            }
        }
    }

    // Build a map of all exports from all modules: module_path -> HashMap<export_name, origin_module_path>
    // This is used for namespace imports (`import * as X from './module'`) to resolve all exports
    let mut all_module_exports: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    // Issue #678: parallel map carrying the *origin name* alongside the
    // origin path. When `ink/build/index.js` says `export { default as
    // render } from './render.js'`, `all_module_exports[ink_path]["render"]
    // = render_js_path` and `all_module_export_origin_names[ink_path]
    // ["render"] = "default"`. The codegen consumer of an import that
    // resolves through this chain forms `perry_fn_<render_js>__default`
    // instead of `perry_fn_<render_js>__render` — without it the linker
    // fails on the missing `_perry_fn_<render_js>__render` symbol.
    let mut all_module_export_origin_names: BTreeMap<String, BTreeMap<String, String>> =
        BTreeMap::new();
    for (path, hir_module) in &ctx.native_modules {
        let path_str = path.to_string_lossy().to_string();
        let exports = all_module_exports.entry(path_str.clone()).or_default();
        // `is_exported` and `exported_objects` also mark PRIVATE backing names
        // that need cross-module symbols. For `function _null() {}; export {
        // _null as null }`, `_null` is link-visible but is not a public module
        // export. Derive the namespace surface from the consumer-visible side
        // of `Export::Named` so an alias does not publish both names (#8904).
        let public_named_exports: std::collections::HashSet<&str> = hir_module
            .exports
            .iter()
            .filter_map(|export| match export {
                perry_hir::Export::Named { exported, .. } => Some(exported.as_str()),
                _ => None,
            })
            .collect();
        // Exported functions
        for func in &hir_module.functions {
            if func.is_exported && public_named_exports.contains(func.name.as_str()) {
                exports.insert(func.name.clone(), path_str.clone());
            }
        }
        // Exported objects (export const x = { ... })
        for obj_name in &hir_module.exported_objects {
            if public_named_exports.contains(obj_name.as_str()) {
                exports.insert(obj_name.clone(), path_str.clone());
            }
        }
        // Exported classes
        for class in &hir_module.classes {
            if class.is_exported && public_named_exports.contains(class.name.as_str()) {
                exports.insert(class.name.clone(), path_str.clone());
            }
        }
        // Exported enums
        for en in &hir_module.enums {
            if en.is_exported && public_named_exports.contains(en.name.as_str()) {
                exports.insert(en.name.clone(), path_str.clone());
            }
        }
        // `export type X` / `export interface X` still lower to an
        // `Export::Named` (so type re-export chains resolve), but they are
        // TYPE-ONLY — erased at runtime, with no `perry_fn_*` symbol. They must
        // not enter the runtime export set: that set drives `import * as ns`
        // materialization (Object.keys/for-in), and a phantom type name there
        // resolves to a bogus closure value that breaks consumers enumerating
        // the namespace (drizzle's `drizzle(pool, { schema })`, where the schema
        // module also `export type Customer = …` alongside the real tables).
        // Named exports (export { foo, bar as baz })
        for export in &hir_module.exports {
            if let perry_hir::Export::Named { local, exported } = export {
                if hir_module.is_type_only_export_binding(local) {
                    continue;
                }
                exports.insert(exported.clone(), path_str.clone());
                // #1758: a LOCAL renamed export of a CLASS
                // (`export { Number$ as Number }`, no `from`) must record the
                // origin (local) name so importers resolve `ns.Number` to the
                // defining class `Number$`. The re-export propagation loop below
                // only records origin names for cross-module
                // `export { X as Y } from "src"`. Without this, the
                // namespace-member class value-read (property_get.rs) looks up
                // `class_ids["Number"]` (the export alias) — a miss — and
                // `S.Number` falls back to the global `Number`, losing all
                // inherited statics (effect's `S.Number.ast` → undefined →
                // Schema decode crash). Declared functions need the same origin
                // mapping when a public alias collides with another local body
                // (`Record3 as Record` beside an unrelated local `Record`), and
                // when a binding aliases one (`export const addRef = add`), so
                // importers see `add`'s one function object under both names.
                // Variable/closure exports remain on the public getter ABI.
                if let Some(origin) = hir_module.declared_export_origin(local, exported) {
                    all_module_export_origin_names
                        .entry(path_str.clone())
                        .or_default()
                        .insert(exported.clone(), origin.clone());
                }
            }
            // A namespace re-export is itself a runtime value export. Record
            // the declaring module as its origin so `export *` barrels carry
            // the namespace name forward and named-import analysis can walk
            // back to the `NamespaceReExport` that defines its shape.
            if let perry_hir::Export::NamespaceReExport { name, .. } = export {
                exports.insert(name.clone(), path_str.clone());
            }
            // ReExport is handled in the propagation loop below (avoids borrow issues)
        }
    }

    // Propagate exports through ExportAll and ReExport chains.
    //
    // #11275: which `export *` source supplied each star-provided entry.
    // An entry copied through `export *` must keep TRACKING its source: the
    // source's own entry can still be refined by a later iteration (its
    // `export { x }` of an imported `x` first records the source module
    // itself as the origin, and only the next pass walks it to the module
    // that declares `x`). Copying once and never revisiting left the barrel
    // pointing at the intermediate module, where `x` is not declared, so
    // the var/function classification missed and importers of the barrel
    // got the intermediate module's zero-arg getter wrapped as a function.
    // Names a module exports explicitly are never recorded here: those
    // shadow `export *` and must not be overwritten.
    let mut star_export_sources: BTreeMap<(String, String), String> = BTreeMap::new();
    // Names each module exports by its own `export { .. }` / `export { .. }
    // from` / `export * as ns`. Those shadow every `export *`; the explicit
    // re-export forms only reach `all_module_exports` inside the loop below,
    // so a star must not claim them in the meantime (and then fight the
    // explicit entry forever).
    let mut explicit_exports: BTreeSet<(String, String)> = BTreeSet::new();
    for (path, hir_module) in &ctx.native_modules {
        let path_str = path.to_string_lossy().to_string();
        for export in &hir_module.exports {
            let name = match export {
                // A type-only `export { T }` is erased; it shadows nothing.
                perry_hir::Export::Named { local, .. }
                    if hir_module.is_type_only_export_binding(local) =>
                {
                    continue
                }
                perry_hir::Export::Named { exported, .. }
                | perry_hir::Export::ReExport { exported, .. } => exported,
                perry_hir::Export::NamespaceReExport { name, .. } => name,
                perry_hir::Export::ExportAll { .. } => continue,
            };
            explicit_exports.insert((path_str.clone(), name.clone()));
        }
    }
    loop {
        // (module_path, export_name, origin_path, origin_name_in_origin,
        // star_source). The fourth tuple element drives Issue #678's
        // per-export origin-name map: when a re-export renames a name across
        // a hop (`export { default as render } from './render.js'`), the
        // consumer must use the *origin* name (`default`) as the symbol
        // suffix, not the consumer-visible one (`render`). The fifth is the
        // `export *` source when the entry came through one (#11275).
        let mut new_export_entries: Vec<(String, String, String, String, Option<String>)> =
            Vec::new();
        for (path, hir_module) in &ctx.native_modules {
            let path_str = path.to_string_lossy().to_string();
            for export in &hir_module.exports {
                match export {
                    perry_hir::Export::ExportAll { source } => {
                        if let Some((resolved_source, _)) =
                            resolve_import_with_context(source, path, &ctx)
                        {
                            let source_path_str = resolved_source.to_string_lossy().to_string();
                            if let Some(source_exports) = all_module_exports.get(&source_path_str) {
                                let current_exports = all_module_exports.get(&path_str);
                                for (name, origin) in source_exports {
                                    // ESM semantics: `export * from "src"`
                                    // re-exports every named export EXCEPT
                                    // `default`. Leaking it made barrels
                                    // claim a default binding they never
                                    // define, which breaks the #4872
                                    // has-default probe that decides whether
                                    // a default import can bind to
                                    // `perry_fn_<src>__default`.
                                    if name == "default" {
                                        continue;
                                    }
                                    let star_key = (path_str.clone(), name.clone());
                                    let current = current_exports.and_then(|e| e.get(name));
                                    let claimed_by = star_export_sources.get(&star_key);
                                    // A name this module already exports
                                    // explicitly (or that another `export *`
                                    // claimed first) is not this star's to
                                    // supply.
                                    let owned_here = !explicit_exports.contains(&star_key)
                                        && match claimed_by {
                                            Some(claimed) => claimed == &source_path_str,
                                            None => current.is_none(),
                                        };
                                    if !owned_here {
                                        continue;
                                    }
                                    // `export * from "src"` doesn't
                                    // rename — origin_name == export_name.
                                    // But if `src` itself remapped this
                                    // name (e.g. `export { default as
                                    // foo } from './x.js'`), propagate
                                    // the deeper origin name across this
                                    // transitive hop.
                                    let deep_origin_name = all_module_export_origin_names
                                        .get(&source_path_str)
                                        .and_then(|m| m.get(name))
                                        .cloned()
                                        .unwrap_or_else(|| name.clone());
                                    let current_origin_name = all_module_export_origin_names
                                        .get(&path_str)
                                        .and_then(|m| m.get(name))
                                        .cloned()
                                        .unwrap_or_else(|| name.clone());
                                    // #11275: re-copy whenever the source's
                                    // entry has moved on since we copied it.
                                    if current != Some(origin)
                                        || current_origin_name != deep_origin_name
                                    {
                                        new_export_entries.push((
                                            path_str.clone(),
                                            name.clone(),
                                            origin.clone(),
                                            deep_origin_name,
                                            Some(source_path_str.clone()),
                                        ));
                                    }
                                }
                            }
                        }
                    }
                    perry_hir::Export::ReExport {
                        source,
                        imported,
                        exported,
                    } => {
                        if let Some((resolved_source, _)) =
                            resolve_import_with_context(source, path, &ctx)
                        {
                            let source_path_str = resolved_source.to_string_lossy().to_string();
                            if let Some(source_exports) = all_module_exports.get(&source_path_str) {
                                if let Some(origin) = source_exports.get(imported) {
                                    let current_exports = all_module_exports.get(&path_str);
                                    let already_correct = current_exports
                                        .and_then(|e| e.get(exported.as_str()))
                                        .map(|v| v == origin)
                                        .unwrap_or(false);
                                    if !already_correct {
                                        // Walk one more hop: if `src` itself
                                        // remapped `imported` to a deeper
                                        // origin name (`src` did its own
                                        // `export { default as imported }
                                        // from "..."`), record THAT deeper
                                        // name so the consumer's symbol-suffix
                                        // resolution skips both hops.
                                        let deep_origin_name = all_module_export_origin_names
                                            .get(&source_path_str)
                                            .and_then(|m| m.get(imported))
                                            .cloned()
                                            .unwrap_or_else(|| imported.clone());
                                        new_export_entries.push((
                                            path_str.clone(),
                                            exported.clone(),
                                            origin.clone(),
                                            deep_origin_name,
                                            None,
                                        ));
                                    }
                                }
                            }
                        }
                    }
                    perry_hir::Export::Named { local, exported } => {
                        // Check if this local was imported from another module
                        for import in &hir_module.imports {
                            for spec in &import.specifiers {
                                let (matches, imported_name) = match spec {
                                    perry_hir::ImportSpecifier::Named { local: l, imported } => {
                                        (l == local, imported.clone())
                                    }
                                    perry_hir::ImportSpecifier::Default { local: l } => {
                                        (l == local, "default".to_string())
                                    }
                                    _ => (false, String::new()),
                                };
                                if matches {
                                    if let Some((resolved_source, _)) =
                                        resolve_import_with_context(&import.source, path, &ctx)
                                    {
                                        let source_path_str =
                                            resolved_source.to_string_lossy().to_string();
                                        if let Some(source_exports) =
                                            all_module_exports.get(&source_path_str)
                                        {
                                            if let Some(origin) = source_exports.get(&imported_name)
                                            {
                                                let current_exports =
                                                    all_module_exports.get(&path_str);
                                                let already_correct = current_exports
                                                    .and_then(|e| e.get(exported.as_str()))
                                                    .map(|v| v == origin)
                                                    .unwrap_or(false);
                                                if !already_correct {
                                                    let deep_origin_name =
                                                        all_module_export_origin_names
                                                            .get(&source_path_str)
                                                            .and_then(|m| m.get(&imported_name))
                                                            .cloned()
                                                            .unwrap_or_else(|| {
                                                                imported_name.clone()
                                                            });
                                                    new_export_entries.push((
                                                        path_str.clone(),
                                                        exported.clone(),
                                                        origin.clone(),
                                                        deep_origin_name,
                                                        None,
                                                    ));
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        if new_export_entries.is_empty() {
            break;
        }
        for (module_path, name, origin, origin_name, star_source) in new_export_entries {
            if let Some(star_source) = star_source {
                // First `export *` to supply a name keeps it; a later star
                // offering the same name is the ambiguous case ESM drops,
                // and letting it overwrite would never reach a fixpoint.
                let claimed = star_export_sources
                    .entry((module_path.clone(), name.clone()))
                    .or_insert_with(|| star_source.clone());
                if *claimed != star_source {
                    continue;
                }
            }
            all_module_exports
                .entry(module_path.clone())
                .or_default()
                .insert(name.clone(), origin);
            // Only record the origin-name entry when it actually differs
            // from the export name (the common identity case is implicit —
            // the codegen helper falls back to the imported name when no
            // entry is present). This keeps the map sparse and easy to
            // reason about. A refined entry (#11275) can also move back to
            // the identity case, so drop a stale rename then.
            if origin_name != name {
                all_module_export_origin_names
                    .entry(module_path)
                    .or_default()
                    .insert(name, origin_name);
            } else if let Some(names) = all_module_export_origin_names.get_mut(&module_path) {
                names.remove(&name);
            }
        }
    }

    // A spilled builder can gain a source-named key in an importing module
    // (a declared-but-uninitialized export is absent until its first write).
    // Nominate that post-initialization content through the SAME layout seed
    // path. This is a prediction, not an execution/order proof: exact layout
    // equality at every call rejects an untaken or differently ordered add.
    for (path, writes) in &object_literal_writes {
        let Some(module) = ctx.native_modules.get(path) else {
            continue;
        };
        for (binding, key) in writes {
            for import in &module.imports {
                if import.type_only || import.runtime_erased {
                    continue;
                }
                let Some(resolved) = &import.resolved_path else {
                    continue;
                };
                let imported = import
                    .specifiers
                    .iter()
                    .find_map(|specifier| match specifier {
                        perry_hir::ImportSpecifier::Named { imported, local }
                            if local == binding =>
                        {
                            Some(imported.as_str())
                        }
                        perry_hir::ImportSpecifier::Default { local } if local == binding => {
                            Some("default")
                        }
                        _ => None,
                    });
                let Some(imported) = imported else {
                    continue;
                };
                let origin = all_module_exports
                    .get(resolved)
                    .and_then(|m| m.get(imported))
                    .unwrap_or(resolved);
                let name = all_module_export_origin_names
                    .get(resolved)
                    .and_then(|m| m.get(imported))
                    .map(String::as_str)
                    .unwrap_or(imported);
                let Some(capability) =
                    exported_object_literals.get_mut(&(origin.clone(), name.to_string()))
                else {
                    continue;
                };
                let Some(shape) = capability.final_shape.as_mut() else {
                    continue;
                };
                // The physical inline bound is already full; appended keys
                // are boxed spill lanes and cannot alter its representation.
                if shape.live >= shape.key_count || capability.field_names.contains(key) {
                    continue;
                }
                shape.keys.extend_from_slice(key.as_bytes());
                shape.keys.push(0);
                shape.key_count += 1;
                capability.field_names.push(key.clone());
            }
        }
    }

    // Also propagate exported_func_param_counts AND exported_func_has_rest
    // through ExportAll/ReExport/Named chains.
    //
    // Drizzle-sqlite blocker: pre-fix the rest-only table only carried entries
    // for the SOURCE module of the function declaration (e.g.
    // `drizzle-orm/better-sqlite3/driver.js::drizzle`), so when a downstream
    // module re-exported it via `export * from "./driver.js"` (the canonical
    // npm-package barrel pattern in `drizzle-orm/better-sqlite3/index.js`),
    // the re-exported entry was never written. Consumers importing `drizzle`
    // from `"drizzle-orm/better-sqlite3"` (resolving to index.js) looked up
    // `(index.js, "drizzle")` in `exported_func_has_rest`, missed → no rest
    // bundling at the call site → `function drizzle(...params)` ran with
    // `params` as raw f64 args instead of a bundled array → `params[0]`
    // indexed into a non-array and read undefined. Symptom: `drizzle(sqlite)`
    // saw `params[0] === undefined`, took the `params[0] === void 0` branch
    // and constructed a fresh `new Client()` (heap wrapper, NOT the
    // small-handle Database the user passed), and every downstream
    // `this.client.prepare(...)` failed with `prepare is not a function`.
    // Refs #645 deeper followup, #488.
    loop {
        let mut new_func_entries: Vec<((String, String), usize, bool)> = Vec::new();
        for (path, hir_module) in &ctx.native_modules {
            let path_str = path.to_string_lossy().to_string();
            for export in &hir_module.exports {
                match export {
                    perry_hir::Export::ExportAll { source } => {
                        if let Some((resolved_source, _)) =
                            resolve_import_with_context(source, path, &ctx)
                        {
                            let source_path_str = resolved_source.to_string_lossy().to_string();
                            for ((src_path, func_name), &param_count) in &exported_func_param_counts
                            {
                                if src_path == &source_path_str {
                                    let key = (path_str.clone(), func_name.clone());
                                    if !exported_func_param_counts.contains_key(&key) {
                                        let has_rest = exported_func_has_rest
                                            .get(&(src_path.clone(), func_name.clone()))
                                            .copied()
                                            .unwrap_or(false);
                                        new_func_entries.push((key, param_count, has_rest));
                                    }
                                }
                            }
                        }
                    }
                    perry_hir::Export::ReExport {
                        source,
                        imported,
                        exported,
                    } => {
                        if let Some((resolved_source, _)) =
                            resolve_import_with_context(source, path, &ctx)
                        {
                            let source_path_str = resolved_source.to_string_lossy().to_string();
                            for ((src_path, func_name), &param_count) in &exported_func_param_counts
                            {
                                if src_path == &source_path_str && func_name == imported {
                                    let key = (path_str.clone(), exported.clone());
                                    if !exported_func_param_counts.contains_key(&key) {
                                        let has_rest = exported_func_has_rest
                                            .get(&(src_path.clone(), func_name.clone()))
                                            .copied()
                                            .unwrap_or(false);
                                        new_func_entries.push((key, param_count, has_rest));
                                    }
                                }
                            }
                        }
                    }
                    perry_hir::Export::Named { local, exported } => {
                        for import in &hir_module.imports {
                            for spec in &import.specifiers {
                                let (matches, imported_name) = match spec {
                                    perry_hir::ImportSpecifier::Named { local: l, imported } => {
                                        (l == local, imported.clone())
                                    }
                                    perry_hir::ImportSpecifier::Default { local: l } => {
                                        (l == local, "default".to_string())
                                    }
                                    _ => (false, String::new()),
                                };
                                if matches {
                                    if let Some((resolved_source, _)) =
                                        resolve_import_with_context(&import.source, path, &ctx)
                                    {
                                        let source_path_str =
                                            resolved_source.to_string_lossy().to_string();
                                        let key_src = (source_path_str, imported_name);
                                        if let Some(&param_count) =
                                            exported_func_param_counts.get(&key_src)
                                        {
                                            let key = (path_str.clone(), exported.clone());
                                            if !exported_func_param_counts.contains_key(&key) {
                                                let has_rest = exported_func_has_rest
                                                    .get(&key_src)
                                                    .copied()
                                                    .unwrap_or(false);
                                                new_func_entries.push((key, param_count, has_rest));
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        if new_func_entries.is_empty() {
            break;
        }
        for (key, param_count, has_rest) in new_func_entries {
            exported_func_param_counts.insert(key.clone(), param_count);
            if has_rest {
                exported_func_has_rest.insert(key, true);
            }
        }
    }

    // Propagate exported_func_return_types through ExportAll/ReExport/Named chains.
    // exported_async_funcs is propagated in the same loop so that re-exported async
    // functions remain marked async at every step in the chain.
    loop {
        let mut new_func_entries: Vec<((String, String), perry_hir::types::Type)> = Vec::new();
        let mut new_async_entries: Vec<(String, String)> = Vec::new();
        for (path, hir_module) in &ctx.native_modules {
            let path_str = path.to_string_lossy().to_string();
            for export in &hir_module.exports {
                match export {
                    perry_hir::Export::ExportAll { source } => {
                        if let Some((resolved_source, _)) =
                            resolve_import_with_context(source, path, &ctx)
                        {
                            let source_path_str = resolved_source.to_string_lossy().to_string();
                            for ((src_path, func_name), return_type) in &exported_func_return_types
                            {
                                if src_path == &source_path_str {
                                    let key = (path_str.clone(), func_name.clone());
                                    if !exported_func_return_types.contains_key(&key) {
                                        new_func_entries.push((key.clone(), return_type.clone()));
                                    }
                                    let async_key = (source_path_str.clone(), func_name.clone());
                                    let propagated_async_key =
                                        (path_str.clone(), func_name.clone());
                                    if exported_async_funcs.contains(&async_key)
                                        && !exported_async_funcs.contains(&propagated_async_key)
                                    {
                                        new_async_entries.push(propagated_async_key);
                                    }
                                }
                            }
                        }
                    }
                    perry_hir::Export::ReExport {
                        source,
                        imported,
                        exported,
                    } => {
                        if let Some((resolved_source, _)) =
                            resolve_import_with_context(source, path, &ctx)
                        {
                            let source_path_str = resolved_source.to_string_lossy().to_string();
                            for ((src_path, func_name), return_type) in &exported_func_return_types
                            {
                                if src_path == &source_path_str && func_name == imported {
                                    let key = (path_str.clone(), exported.clone());
                                    if !exported_func_return_types.contains_key(&key) {
                                        new_func_entries.push((key.clone(), return_type.clone()));
                                    }
                                    let async_key = (source_path_str.clone(), func_name.clone());
                                    let propagated_async_key = (path_str.clone(), exported.clone());
                                    if exported_async_funcs.contains(&async_key)
                                        && !exported_async_funcs.contains(&propagated_async_key)
                                    {
                                        new_async_entries.push(propagated_async_key);
                                    }
                                }
                            }
                        }
                    }
                    perry_hir::Export::Named { local, exported } => {
                        for import in &hir_module.imports {
                            for spec in &import.specifiers {
                                let (matches, imported_name) = match spec {
                                    perry_hir::ImportSpecifier::Named { local: l, imported } => {
                                        (l == local, imported.clone())
                                    }
                                    perry_hir::ImportSpecifier::Default { local: l } => {
                                        (l == local, "default".to_string())
                                    }
                                    _ => (false, String::new()),
                                };
                                if matches {
                                    if let Some((resolved_source, _)) =
                                        resolve_import_with_context(&import.source, path, &ctx)
                                    {
                                        let source_path_str =
                                            resolved_source.to_string_lossy().to_string();
                                        let key_src = (source_path_str, imported_name);
                                        if let Some(return_type) =
                                            exported_func_return_types.get(&key_src)
                                        {
                                            let key = (path_str.clone(), exported.clone());
                                            if !exported_func_return_types.contains_key(&key) {
                                                new_func_entries
                                                    .push((key.clone(), return_type.clone()));
                                            }
                                            let propagated_async_key =
                                                (path_str.clone(), exported.clone());
                                            if exported_async_funcs.contains(&key_src)
                                                && !exported_async_funcs
                                                    .contains(&propagated_async_key)
                                            {
                                                new_async_entries.push(propagated_async_key);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        if new_func_entries.is_empty() && new_async_entries.is_empty() {
            break;
        }
        for (key, return_type) in new_func_entries {
            exported_func_return_types.insert(key, return_type);
        }
        for key in new_async_entries {
            exported_async_funcs.insert(key);
        }
    }

    // Propagate class re-exports through ExportAll/ReExport/Named chains
    loop {
        let mut new_entries: Vec<((String, String), &perry_hir::Class)> = Vec::new();
        for (path, hir_module) in &ctx.native_modules {
            let path_str = path.to_string_lossy().to_string();
            for export in &hir_module.exports {
                match export {
                    perry_hir::Export::ExportAll { source } => {
                        if let Some((resolved_source, _)) =
                            resolve_import_with_context(source, path, &ctx)
                        {
                            let source_path_str = resolved_source.to_string_lossy().to_string();
                            for ((src_path, class_name), class) in &exported_classes {
                                if src_path == &source_path_str {
                                    let key = (path_str.clone(), class_name.clone());
                                    if !exported_classes.contains_key(&key) {
                                        new_entries.push((key, *class));
                                    }
                                }
                            }
                        }
                    }
                    perry_hir::Export::ReExport {
                        source,
                        imported,
                        exported,
                    } => {
                        if let Some((resolved_source, _)) =
                            resolve_import_with_context(source, path, &ctx)
                        {
                            let source_path_str = resolved_source.to_string_lossy().to_string();
                            for ((src_path, class_name), class) in &exported_classes {
                                if src_path == &source_path_str && class_name == imported {
                                    let key = (path_str.clone(), exported.clone());
                                    if !exported_classes.contains_key(&key) {
                                        new_entries.push((key, *class));
                                    }
                                }
                            }
                        }
                    }
                    perry_hir::Export::Named { local, exported } => {
                        for import in &hir_module.imports {
                            for spec in &import.specifiers {
                                let (matches, imported_name) = match spec {
                                    perry_hir::ImportSpecifier::Named { local: l, imported } => {
                                        (l == local, imported.clone())
                                    }
                                    perry_hir::ImportSpecifier::Default { local: l } => {
                                        (l == local, "default".to_string())
                                    }
                                    _ => (false, String::new()),
                                };
                                if matches {
                                    if let Some((resolved_source, _)) =
                                        resolve_import_with_context(&import.source, path, &ctx)
                                    {
                                        let source_path_str =
                                            resolved_source.to_string_lossy().to_string();
                                        let key_src = (source_path_str, imported_name);
                                        if let Some(class) = exported_classes.get(&key_src) {
                                            let key = (path_str.clone(), exported.clone());
                                            if !exported_classes.contains_key(&key) {
                                                new_entries.push((key, *class));
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        if new_entries.is_empty() {
            break;
        }
        for (key, class) in new_entries {
            exported_classes.insert(key, class);
        }
    }

    let target = args.target.clone();

    // Fail-fast for HarmonyOS: without the OHOS SDK we can't cross-compile the
    // runtime or invoke the link, and the downstream error chain is two
    // confusing messages instead of one. Check up front unless a prebuilt
    // harmonyos runtime is already on disk (the npm-distribution case, once
    // that ships). `find_runtime_library` is a borrowed-result, so we inspect
    // without propagating errors.
    if matches!(
        target.as_deref(),
        Some("harmonyos") | Some("harmonyos-simulator")
    ) && find_harmonyos_sdk().is_none()
        && find_runtime_library(target.as_deref()).is_err()
    {
        anyhow::bail!(
            "OHOS SDK not found. --target {} needs the OpenHarmony native SDK \
             (clang + musl sysroot) to cross-compile perry-runtime.\n\n\
             Install DevEco Studio from https://developer.huawei.com/consumer/en/develop \
             (the SDK ships under Preferences → SDK Platforms → OpenHarmony), or \
             download the standalone \"OpenHarmony SDK\" bundle.\n\n\
             Then export OHOS_SDK_HOME pointing at the SDK root — the directory \
             that contains `native/llvm/bin/clang` and `native/sysroot/`.\n\n\
             Common defaults already probed:\n  \
             - $HOME/Library/Huawei/Sdk  (macOS DevEco default)\n  \
             - $HOME/Huawei/Sdk          (Linux DevEco default)",
            target.as_deref().unwrap()
        );
    }

    // Pre-compute feature flags (moved out of parallel loop to avoid ctx mutation)
    // Whole-program: may `main` end without the event loop (binary size)?
    let program_is_synchronous = super::sync_program::program_is_synchronous(&ctx);
    let compiled_features: Vec<String> = if let Some(ref features_str) = args.features {
        let mut features: Vec<String> = features_str
            .split(',')
            .map(|f| f.trim().to_string())
            .filter(|f| !f.is_empty())
            .collect();
        let is_mobile = is_android_target(target.as_deref())
            || matches!(
                target.as_deref(),
                Some("ios")
                    | Some("ios-simulator")
                    | Some("visionos")
                    | Some("visionos-simulator")
                    | Some("watchos")
                    | Some("watchos-simulator")
                    | Some("tvos")
                    | Some("tvos-simulator")
                    | Some("harmonyos")
                    | Some("harmonyos-simulator")
            );
        if is_mobile {
            features.retain(|f| f != "plugins");
        }
        if features.iter().any(|f| f == "plugins") {
            ctx.needs_plugins = true;
        }
        // Auto-enable the HarmonyOS NAPI entry wrapper. Without this the
        // linked .so has no `napi_module_register` call and the ArkTS shim
        // fails at import time with "module entry not found".
        if matches!(
            target.as_deref(),
            Some("harmonyos") | Some("harmonyos-simulator")
        ) && !features.iter().any(|f| f == "ohos-napi")
        {
            features.push("ohos-napi".to_string());
        }
        features
    } else if matches!(
        target.as_deref(),
        Some("harmonyos") | Some("harmonyos-simulator")
    ) {
        // User didn't pass --features at all; still auto-enable ohos-napi.
        vec!["ohos-napi".to_string()]
    } else {
        Vec::new()
    };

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

    // #1110 (follow-up): every loaded `perry.nativeLibrary` static
    // archive carries unresolved references to `perry_ffi_promise_new`
    // / `perry_ffi_promise_resolve_bits` / `perry_ffi_spawn_blocking`
    // (the C-ABI shims that perry-ffi declares and perry-stdlib
    // defines — see `crates/perry-stdlib/src/perry_ffi_async.rs`).
    // Wrappers like `@perryts/storekit` invariably use them — every
    // `returns: "promise"` manifest entry compiles to a perry-ffi
    // call site that pulls the symbol in. If the user's TS source
    // never touched anything else from `perry-stdlib`'s surface, the
    // existing `ctx.needs_stdlib` heuristic stayed `false` and the
    // link command was `Linking (runtime-only)…`, with the
    // perry_ffi_* symbols then surfacing as `Undefined symbols for
    // architecture arm64` at the final ld step. Force-enable stdlib
    // linkage whenever any nativeLibrary manifest is loaded.
    // Android UI also calls the perry-ffi async shims, even when the TS
    // program imports only perry/ui. Decide this before optimized-library
    // selection and the undefined-symbol scan, not just at the final link.
    if !ctx.native_libraries.is_empty() || (ctx.needs_ui && is_android_target(target.as_deref())) {
        ctx.needs_stdlib = true;
    }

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
        && std::env::var_os(super::source_need::KNOB).is_none()
        && !args.no_cache
        && !cache_env_disabled
        && !verify_native_regions
        && typed_feedback.is_none()
        && !perry_codegen::fallback_diag::enabled();
    // Target dir name for the cache layout. Using the resolved LLVM triple
    // keeps cross-compile caches from colliding with native-host caches.
    let cache_target_dir = target.as_deref().unwrap_or("host");
    let object_cache = ObjectCache::new(&ctx.cache_dir, cache_target_dir, cache_enabled);
    let perry_version = env!("CARGO_PKG_VERSION");

    // Issue #100: precompute the dynamic-import plumbing so the rayon
    // per-module compile worker has everything it needs.
    //
    //  1. `dyn_target_paths`: every native-module path that is the
    //     target of at least one `await import("...")` site anywhere
    //     in the program. Those modules need a `__perry_ns_<prefix>`
    //     global emitted + populated at the end of their `__init`.
    //  2. `path_to_module_name`: lookup from resolved path back to the
    //     `Module::name` string used for flatten_exports / Export
    //     source-key resolution.
    //  3. `per_module_namespace_entries`: for each dynamic-import
    //     target, the resolved `NamespaceEntry` list — driven by
    //     `flatten_exports` then enriched with kind info (Var /
    //     Function / Class / NestedNamespace) by walking the source
    //     module's HIR. Computed once here so the parallel codegen
    //     workers don't need cross-module HIR access.
    //  4. `per_module_dyn_import_targets`: for each module's own
    //     `Expr::DynamicImport` sites, the map from path-arg string
    //     to target sanitized prefix. Codegen at the dispatch site
    //     reads `@__perry_ns_<target_prefix>`.
    let sanitize_module_name = perry_codegen::symbol_names::module_prefix;
    let mut path_to_module_name: HashMap<PathBuf, String> = HashMap::new();
    let mut module_name_to_path: HashMap<String, PathBuf> = HashMap::new();
    for (path, hir_module) in &ctx.native_modules {
        path_to_module_name.insert(path.clone(), hir_module.name.clone());
        module_name_to_path.insert(hir_module.name.clone(), path.clone());
    }
    // The CJS wrapper always materializes the evaluated `module.exports` as
    // the synthetic top-level `_cjs` binding. Keep this structural check here
    // (rather than keying on `.cjs`) because CommonJS packages commonly use
    // `.js` files too.
    // Build normalized export views for `flatten_exports`. Each
    // module's `Export::ReExport::source`, `Export::ExportAll::source`,
    // and `Export::NamespaceReExport::source` strings hold the raw
    // specifier as written in source (`"./inner.ts"`); flatten_exports
    // keys its lookup on `Module::name`. Rewrite the source field of
    // every export to the target module's `Module::name` (via
    // `resolve_import` → `path_to_module_name`) so the cross-module
    // lookup resolves the right HIR. Borrow declarations instead of cloning
    // every module's function bodies and retained source text.
    let mut module_name_to_module: HashMap<String, super::export_analysis::ExportAnalysis<'_>> =
        HashMap::new();
    for (path, hir_module) in &ctx.native_modules {
        let mut rewritten = super::export_analysis::ExportAnalysis::new(hir_module);
        for export in rewritten.exports.iter_mut() {
            match export {
                perry_hir::Export::ReExport { source, .. }
                | perry_hir::Export::ExportAll { source }
                | perry_hir::Export::NamespaceReExport { source, .. } => {
                    if let Some((resolved_path, _)) =
                        resolve_import_with_context(source, path, &ctx)
                    {
                        if let Some(name) = path_to_module_name.get(&resolved_path) {
                            *source = name.clone();
                        }
                    }
                }
                perry_hir::Export::Named { .. } => {}
            }
        }
        // #6304: `flatten_exports` also has to resolve `export { run }` where
        // `run` is an IMPORT binding (`import { run } from "./chunk.js"` — the
        // shape esbuild/bun emit for a shared chunk under `--splitting`). That
        // walk reads `Import::source`, which likewise holds the raw specifier,
        // so normalize it to `Module::name` on the same terms as the export
        // sources above. Unresolvable / native sources are left verbatim; the
        // resolver's `lookup` then misses and it falls back to the local
        // behaviour instead of naming a module that has no HIR.
        for import in rewritten.imports.iter_mut() {
            if import.is_native {
                continue;
            }
            if let Some((resolved_path, _)) =
                resolve_import_with_context(&import.source, path, &ctx)
            {
                if let Some(name) = path_to_module_name.get(&resolved_path) {
                    import.source = name.clone();
                }
            }
        }
        module_name_to_module.insert(hir_module.name.clone(), rewritten);
    }
    // Set of native-module paths that are dynamic-import targets. We
    // also build a parallel set keyed by Module::name for flatten_exports.
    let mut dyn_target_paths: std::collections::HashSet<PathBuf> = std::collections::HashSet::new();
    for hir_module in ctx.native_modules.values() {
        for import in &hir_module.imports {
            // `is_dynamic` covers dynamic-only synthetic edges;
            // `is_dynamic_target` (#1672) covers a static edge that is
            // ALSO the target of a dynamic `import()` in the same module.
            // Both need the target to emit `@__perry_ns_<prefix>`.
            if import.type_only || import.runtime_erased {
                continue;
            }
            if let Some(rp) = &import.resolved_path {
                // A static namespace value uses the same module-owned object
                // even when no dynamic import happens to request it too.
                let static_namespace = import.specifiers.iter().any(|specifier| match specifier {
                    perry_hir::ImportSpecifier::Namespace { .. } => true,
                    perry_hir::ImportSpecifier::Default { .. } => !all_module_exports
                        .get(rp)
                        .is_some_and(|exports| exports.contains_key("default")),
                    _ => false,
                });
                if import.is_dynamic || import.is_dynamic_target || static_namespace {
                    dyn_target_paths.insert(PathBuf::from(rp));
                }
            }
        }
    }

    // A module that namespace-imports ITSELF (`import * as Self from
    // "./this-module.ts"`) is its own namespace consumer: it needs its own
    // `@__perry_ns_<prefix>` global emitted and populated, which is what
    // membership in this set means. The populator runs before the module's
    // top-level body (see `CompileOptions::namespace_self_import`), because
    // that body may hand the whole namespace to a function that enumerates it
    // — trails' activesupport does exactly that through `include()`.
    for (path, hir_module) in &ctx.native_modules {
        let self_namespace_import = hir_module.imports.iter().any(|import| {
            !import.type_only
                && !import.runtime_erased
                && import
                    .specifiers
                    .iter()
                    .any(|spec| matches!(spec, perry_hir::ImportSpecifier::Namespace { .. }))
                && import
                    .resolved_path
                    .as_deref()
                    .is_some_and(|resolved| Path::new(resolved) == path.as_path())
        });
        if self_namespace_import {
            dyn_target_paths.insert(path.clone());
        }
    }
    // #7189: `export * as ns from "./m.ts"` names a member whose VALUE is
    // another module's namespace object. That object is exactly what
    // `@__perry_ns_<prefix>` already holds for dynamic-import targets, and
    // `emit_namespace_populator` already builds it correctly — including nested
    // namespaces of its own, recursively. So rather than invent a second way to
    // materialize one, mark every namespace-re-export TARGET as needing that
    // global, and point the member at it.
    //
    // Keyed by re-exporting module path → exported alias → target module path.
    let mut namespace_reexport_targets: HashMap<String, BTreeMap<String, PathBuf>> = HashMap::new();
    let lookup = |name: &str| module_name_to_module.get(name);
    let mut deferred_namespace_export_targets = std::collections::HashMap::new();
    for (path, hir_module) in &ctx.native_modules {
        // Do not stop at declarations written directly in this module. A
        // namespace value retains its identity through ordinary named and
        // export-all barrels too:
        //
        //   export * as util from "./util.js";  // core/index
        //   export { util } from "./core/index.js"; // external
        //   export * from "./external.js";      // public entry
        //
        // `flatten_exports` already follows those chains (and imported local
        // aliases) cycle-safely. Reusing its `nested_namespace_of` provenance
        // keeps the member pointed at the defining module's namespace instead
        // of inventing a callable/getter symbol in whichever barrel happened
        // to expose it last.
        for flat in perry_hir::flatten_exports(&hir_module.name, &lookup) {
            let Some(nested_name) = flat.nested_namespace_of else {
                continue;
            };
            let Some(target_path) = module_name_to_path.get(&nested_name).cloned() else {
                // Native namespaces (`node:path`, etc.) are classified by the
                // namespace-populator path and do not have a native-module
                // object/global to register here.
                continue;
            };
            if flat.nested_namespace_deferred {
                deferred_namespace_export_targets.insert(
                    (path.to_string_lossy().to_string(), flat.name.clone()),
                    target_path.clone(),
                );
            }
            namespace_reexport_targets
                .entry(path.to_string_lossy().to_string())
                .or_default()
                .insert(flat.name, target_path.clone());
            // The target needs its own `@__perry_ns_` global emitted and
            // populated, which is what being in this set means.
            dyn_target_paths.insert(target_path);
        }
    }

    // Per-module precomputed namespace_entries (keyed by path).
    let mut per_module_namespace_entries: HashMap<PathBuf, Vec<perry_codegen::NamespaceEntry>> =
        HashMap::new();
    // CommonJS (and JSON) namespaces that also take the evaluated
    // `module.exports` keys at run time: Bun's interop exposes them all, and
    // the static lexer only sees the literal shapes.
    let mut cjs_namespace_paths: HashSet<PathBuf> = HashSet::new();
    for target_path in &dyn_target_paths {
        let target_hir = match ctx.native_modules.get(target_path) {
            Some(m) => m,
            None => continue, // native/JS module — handled elsewhere
        };
        let target_name = target_hir.name.clone();
        let lookup = |s: &str| module_name_to_module.get(s);
        let flat = perry_hir::flatten_exports(&target_name, &lookup);
        let mut entries: Vec<perry_codegen::NamespaceEntry> = Vec::new();
        for fe in flat {
            // Locate source module's HIR (where the binding lives).
            let source_mod = module_name_to_module
                .get(&fe.source_module)
                .map(|view| view.module);
            // `flatten_exports` intentionally retains interfaces and aliases
            // so the type resolver can follow their barrel chains. A dynamic
            // import or nested namespace re-export is a JavaScript object,
            // though, and must not expose those erased declarations as own
            // enumerable properties with `undefined` values (#8904).
            if fe.nested_namespace_of.is_none()
                && source_mod
                    .map(|module| module.is_type_only_export_binding(&fe.source_local))
                    .unwrap_or(false)
            {
                continue;
            }
            let source_prefix = source_mod
                .map(|m| sanitize_module_name(&m.name))
                .unwrap_or_else(|| sanitize_module_name(&fe.source_module));
            let kind = if let Some(nested) = &fe.nested_namespace_of {
                if !module_name_to_module.contains_key(nested)
                    && perry_hir::is_native_module_specifier(nested)
                {
                    perry_codegen::NamespaceEntryKind::NativeNamespace {
                        specifier: nested.clone(),
                    }
                } else {
                    let nested_prefix = module_name_to_module
                        .get(nested)
                        .map(|view| sanitize_module_name(&view.module.name))
                        .unwrap_or_else(|| sanitize_module_name(nested));
                    if fe.nested_namespace_deferred {
                        perry_codegen::NamespaceEntryKind::DeferredNamespace {
                            source_prefix: nested_prefix,
                        }
                    } else {
                        perry_codegen::NamespaceEntryKind::NestedNamespace {
                            source_prefix: nested_prefix,
                        }
                    }
                }
            } else if fe.source_module == target_name {
                // Local binding — find what kind it is in target_hir.
                if let Some(func) = target_hir
                    .functions
                    .iter()
                    .find(|f| f.name == fe.source_local)
                {
                    perry_codegen::NamespaceEntryKind::LocalFunction {
                        wrap_symbol: namespace_local_function_wrapper_symbol(
                            &target_hir.name,
                            &func.name,
                        ),
                    }
                } else if let Some(class) = target_hir
                    .classes
                    .iter()
                    .find(|c| c.name == fe.source_local)
                {
                    perry_codegen::NamespaceEntryKind::LocalClass { class_id: class.id }
                } else if let Some(global) = target_hir
                    .globals
                    .iter()
                    .find(|g| g.name == fe.source_local)
                {
                    let gname = format!(
                        "perry_global_{}__{}",
                        sanitize_module_name(&target_hir.name),
                        global.id
                    );
                    perry_codegen::NamespaceEntryKind::LocalVar { global_name: gname }
                } else if let Some(func) = target_hir
                    .exported_functions
                    .iter()
                    .find(|(n, _)| n == &fe.source_local || n == &fe.name)
                    .and_then(|(_, fid)| target_hir.functions.iter().find(|f| f.id == *fid))
                {
                    // Alias export bound to a declared function
                    // (`export const decodeEffect = decodeUnknownEffect`).
                    // The ForeignVar fallback below getter-CALLS
                    // `perry_fn_<mod>__<alias>` — but for aliases that symbol
                    // is the #460 forwarding wrapper (the function body), so
                    // the populator EXECUTED the function with zeroed args at
                    // module init (Effect SchemaParser: decodeUnknownEffect
                    // ran during init → "Cannot read properties of undefined
                    // (reading 'checks')"). Resolve to the ORIGIN function's
                    // closure singleton instead, matching plain declarations.
                    perry_codegen::NamespaceEntryKind::LocalFunction {
                        wrap_symbol: namespace_local_function_wrapper_symbol(
                            &target_hir.name,
                            &func.name,
                        ),
                    }
                } else {
                    // Best-effort: treat unknown locals as Var sourced
                    // by getter. This covers re-export shapes that the
                    // local-detection misses; the cross-module getter
                    // for the same module returns the value too.
                    perry_codegen::NamespaceEntryKind::ForeignVar {
                        source_prefix: sanitize_module_name(&target_hir.name),
                        source_local: fe.source_local.clone(),
                    }
                }
            } else {
                // Cross-module binding. Determine if it's a function in
                // the source module so codegen can emit the closure
                // singleton path; otherwise treat as a foreign var
                // (`perry_fn_<src>__<local>()` getter).
                if let Some(src) = source_mod {
                    if let Some(func) = src.functions.iter().find(|f| f.name == fe.source_local) {
                        perry_codegen::NamespaceEntryKind::ForeignFunction {
                            source_prefix: source_prefix.clone(),
                            source_local: fe.source_local.clone(),
                            param_count: func.params.len(),
                        }
                    } else if let Some(class) =
                        src.classes.iter().find(|c| c.name == fe.source_local)
                    {
                        perry_codegen::NamespaceEntryKind::LocalClass { class_id: class.id }
                    } else if let Some(func) = src
                        .exported_functions
                        .iter()
                        .find(|(n, _)| n == &fe.source_local || n == &fe.name)
                        .and_then(|(_, fid)| src.functions.iter().find(|f| f.id == *fid))
                    {
                        // Cross-module alias of a declared function — same
                        // hazard as the local-binding arm above: the
                        // ForeignVar getter-call would EXECUTE the forwarding
                        // wrapper. Route to the origin function's closure
                        // singleton via ForeignFunction under its ORIGIN name.
                        perry_codegen::NamespaceEntryKind::ForeignFunction {
                            source_prefix: source_prefix.clone(),
                            source_local: func.name.clone(),
                            param_count: func.params.len(),
                        }
                    } else {
                        perry_codegen::NamespaceEntryKind::ForeignVar {
                            source_prefix: source_prefix.clone(),
                            source_local: fe.source_local.clone(),
                        }
                    }
                } else {
                    perry_codegen::NamespaceEntryKind::ForeignVar {
                        source_prefix: source_prefix.clone(),
                        source_local: fe.source_local.clone(),
                    }
                }
            };
            entries.push(perry_codegen::NamespaceEntry {
                name: fe.name,
                kind,
            });
        }
        // A JSON module is `module.exports` too: `require("./x.json")` is the
        // parsed value.
        if is_wrapped_cjs(target_hir) || target_path.extension().is_some_and(|ext| ext == "json") {
            if ctx.bun_platform {
                cjs_namespace_paths.insert(target_path.clone());
            }
            // Node's CJS namespace has two aliases for the exact evaluated
            // `module.exports` object. Do not clone/project it: identity with
            // require(), the default import, and shared nested values matters.
            let default_kind = entries
                .iter()
                .find(|entry| entry.name == "default")
                .map(|entry| entry.kind.clone())
                .unwrap_or_else(|| perry_codegen::NamespaceEntryKind::ForeignVar {
                    source_prefix: sanitize_module_name(&target_hir.name),
                    source_local: "default".to_string(),
                });
            if !entries.iter().any(|entry| entry.name == "default") {
                entries.push(perry_codegen::NamespaceEntry {
                    name: "default".to_string(),
                    kind: default_kind.clone(),
                });
            }
            if !entries.iter().any(|entry| entry.name == "module.exports") {
                entries.push(perry_codegen::NamespaceEntry {
                    name: "module.exports".to_string(),
                    kind: default_kind,
                });
            }
        }
        // A CommonJS module's record binding is plumbing, not a member.
        entries.retain(|entry| !perry_hir::is_cjs_record_export(&entry.name));
        // ECMA-262 10.4.6: a namespace's string keys are its export names
        // in code-unit order; the namespace layout is that sequence.
        entries.sort_by(|a, b| a.name.encode_utf16().cmp(b.name.encode_utf16()));
        per_module_namespace_entries.insert(target_path.clone(), entries);
    }
    // Namespace entries own their results; release the normalized edge views.
    drop(module_name_to_module);
    // For each consumer module, map every `Expr::DynamicImport` arg-path
    // string (as resolved in `collect_modules`) to the target's
    // sanitized prefix. Built by scanning the consumer's imports for
    // `is_dynamic == true` (dynamic-only edges) or `is_dynamic_target ==
    // true` (#1672: a static edge that is also a dynamic-import target)
    // and reading the `source` + `resolved_path`.
    let mut per_module_dyn_import_targets: HashMap<PathBuf, HashMap<String, String>> =
        HashMap::new();
    // Every compiled worker entry under its absolute paths (the spelling the
    // program used and the canonical one). The entry's `main` registers them
    // with the runtime worker entry table.
    let mut worker_entries: BTreeSet<(String, String)> = BTreeSet::new();
    for (path, hir_module) in &ctx.native_modules {
        let mut local_map: HashMap<String, String> = HashMap::new();
        let mut worker_paths = HashSet::new();
        perry_hir::for_each_worker_new(hir_module, &mut |expr| {
            if let perry_hir::Expr::WorkerNew { paths, .. } = expr {
                worker_paths.extend(paths.iter().cloned());
            }
        });
        for import in &hir_module.imports {
            if !(import.is_dynamic || import.is_dynamic_target) {
                continue;
            }
            let rp = match &import.resolved_path {
                Some(p) => PathBuf::from(p),
                None => {
                    // #1671: a dynamic `import('hono/jsx/server')` resolves to a
                    // known node-submodule with no compiled-source backing — the
                    // runtime ships its namespace. Record a sentinel prefix the
                    // dynamic-import codegen recognises and routes to
                    // `js_node_submodule_namespace` (instead of rejecting).
                    if let Some(key) =
                        self::collect_modules::known_node_submodule_key(&import.source)
                    {
                        local_map.insert(import.source.clone(), format!("__node_submod__{}", key));
                    } else if import.is_native {
                        // #1673: a dynamic `import('node:crypto')` /
                        // `import('node:util')` targets a general native builtin
                        // that is NOT in the node-submodule table and has no
                        // compiled-source backing. The runtime builds its
                        // namespace object via `js_create_native_module_namespace`
                        // (the same object `require('node:crypto')` and `import *
                        // as` produce). Record a `__native_mod__<name>` sentinel,
                        // keyed by the `node:`-stripped module name, that the
                        // dynamic-import codegen routes to that builder. An
                        // unsupported builtin never reaches here (`is_native` is
                        // false for it → no map entry → the dispatch rejects,
                        // matching Node's failure mode).
                        let native_name = import
                            .source
                            .strip_prefix("node:")
                            .unwrap_or(&import.source);
                        local_map.insert(
                            import.source.clone(),
                            format!("__native_mod__{}", native_name),
                        );
                    }
                    continue;
                }
            };
            let target_name = match path_to_module_name.get(&rp) {
                Some(n) => n.clone(),
                None => continue,
            };
            let target_prefix = sanitize_module_name(&target_name);
            if worker_paths.contains(&import.source) {
                // Preserve the lexical URL spelling, including .js -> .ts
                // resolution and Bun virtual roots. Canonicalizing here would
                // lose the href produced by new URL(path, import.meta.url).
                let file_url = if Path::new(&import.source).is_absolute() {
                    url::Url::from_file_path(&import.source).ok()
                } else {
                    url::Url::from_file_path(path)
                        .ok()
                        .and_then(|base| base.join(&import.source).ok())
                };
                if let Some(url) = file_url {
                    if let Ok(path) = url.to_file_path() {
                        let path = path.to_string_lossy().into_owned();
                        worker_entries.insert((path.clone(), target_prefix.clone()));
                        local_map.insert(path, target_prefix.clone());
                    }
                    local_map.insert(url.to_string(), target_prefix.clone());
                }
                worker_entries.insert((rp.to_string_lossy().into_owned(), target_prefix.clone()));
            }
            local_map.insert(import.source.clone(), target_prefix);
        }
        if !local_map.is_empty() {
            per_module_dyn_import_targets.insert(path.clone(), local_map);
        }
    }
    // Worker entries named only by `new URL("<literal>", import.meta.url)`.
    for (lexical, canonical) in &ctx.worker_url_entries {
        let Some(target_name) = path_to_module_name.get(canonical) else {
            continue;
        };
        let target_prefix = sanitize_module_name(target_name);
        for path in [lexical, canonical] {
            worker_entries.insert((path.to_string_lossy().into_owned(), target_prefix.clone()));
        }
    }
    // The program entry is already compiled. It is a valid worker entry even
    // when a filename expression (e.g. __filename or fileURLToPath) is opaque
    // to call-site discovery; register it through the existing entry table.
    if program_has_worker {
        if let Some(module) = ctx.native_modules.get(&entry_path) {
            let prefix = sanitize_module_name(&module.name);
            worker_entries.insert((entry_path.to_string_lossy().into_owned(), prefix.clone()));
            if let Ok(lexical) = std::path::absolute(&args.input) {
                worker_entries.insert((lexical.to_string_lossy().into_owned(), prefix));
            }
        }
    }
    perry_codegen::set_worker_entries(worker_entries.into_iter().collect());

    let total_codegen_modules = ctx.native_modules.len();
    let codegen_modules_started = AtomicUsize::new(0);
    let codegen_modules_completed = AtomicUsize::new(0);
    let codegen_started = Instant::now();
    let codegen_progress_enabled = matches!(format, OutputFormat::Text)
        && std::env::var("PERRY_CODEGEN_PROGRESS").as_deref() != Ok("0");
    // One budget of CPU slots and memory for every module job and LLVM unit
    // worker of this compile (`perry_codegen::workers`, `module_schedule`).
    let (codegen_budget, budget_probe) = perry_codegen::workers::CodegenBudget::for_this_machine();
    let codegen_budget = std::sync::Arc::new(codegen_budget);
    let codegen_modules: Vec<PathBuf> = ctx.native_modules.keys().cloned().collect();
    let module_memory_estimates: Vec<u64> = codegen_modules
        .iter()
        .map(|path| module_codegen_memory_estimate(path, &ctx.native_modules[path]))
        .collect();
    let module_start_order = super::module_schedule::start_order(&module_memory_estimates);
    let module_jobs = configured_module_codegen_threads(
        total_codegen_modules,
        codegen_budget.admissible_jobs(module_memory_estimates.iter().copied().min().unwrap_or(0)),
    );
    if matches!(format, OutputFormat::Text) && total_codegen_modules > 1 {
        let gib = |bytes: u64| bytes as f64 / (1u64 << 30) as f64;
        let probed =
            |bytes: Option<u64>| bytes.map_or("n/a".to_string(), |b| format!("{:.1} GiB", gib(b)));
        eprintln!(
            "[perry] codegen: budget: {} CPU slots ({}), {:.1} GiB memory \
             (MemAvailable {}, cgroup headroom {}{}); up to {module_jobs} module jobs, \
             largest first (override with PERRY_MODULE_JOBS / PERRY_CODEGEN_UNIT_JOBS / \
             PERRY_CODEGEN_CPU_SLOTS / PERRY_CODEGEN_MEMORY_MB)",
            codegen_budget.cpus(),
            match (budget_probe.cpu_slots_override, budget_probe.physical_cores) {
                (Some(_), _) => format!(
                    "PERRY_CODEGEN_CPU_SLOTS set; {} hardware threads available",
                    budget_probe.threads
                ),
                (None, Some(_)) => format!(
                    "physical cores; {} hardware threads available",
                    budget_probe.threads
                ),
                (None, None) => "hardware threads; core topology unreadable".to_string(),
            },
            gib(codegen_budget.memory()),
            probed(budget_probe.mem_available),
            probed(budget_probe.cgroup_headroom),
            if budget_probe.memory_override.is_some() {
                ", PERRY_CODEGEN_MEMORY_MB set"
            } else {
                ""
            },
        );
        if let Some(&largest) = module_start_order.first() {
            eprintln!(
                "[perry] codegen: largest module estimate {:.2} GiB ({}); total {:.1} GiB over {} modules",
                gib(module_memory_estimates[largest]),
                ctx.native_modules[&codegen_modules[largest]].name,
                gib(module_memory_estimates.iter().sum()),
                total_codegen_modules
            );
        }
    }
    // Where this compile's objects go — see `compile/object_staging.rs`.
    //
    // #7167: only a compile that is going to *link* gets a temp staging
    // directory, and that directory is removed by `Drop` rather than by a
    // cleanup call each exit has to remember. `--no-link` gets none at all:
    // its objects are the product, so they are delivered to `-o` and stay
    // there. The old code created the staging dir unconditionally and removed
    // it on the two link exits only, so every `--no-link` compile leaked one
    // — unbounded in compiles, because the name carries pid + nanos.
    let object_staging: Option<object_staging::StagingDir> = if args.no_link {
        None
    } else {
        let staging = object_staging::StagingDir::create()?;
        if args.keep_intermediates {
            // `--keep-intermediates` is the single opt-in for keeping the
            // staged objects. Disarmed once, here, where the directory is
            // created — not re-checked at each exit.
            staging.keep();
        }
        Some(staging)
    };
    let no_link_destination =
        object_staging::NoLinkDestination::resolve(args.output.as_deref(), total_codegen_modules);
    let object_output_dir: PathBuf = match &object_staging {
        Some(staging) => staging.path().to_path_buf(),
        None => {
            no_link_destination.prepare()?;
            no_link_destination.dir().to_path_buf()
        }
    };
    // ImportedClass stores a defining-module symbol prefix, while scoped type
    // aliases must be resolved against that module's HIR. Build the inverse
    // once rather than rescanning every module for every transitive class in
    // every parallel codegen job.
    let native_module_paths_by_prefix: std::collections::HashMap<String, PathBuf> = ctx
        .native_modules
        .keys()
        .map(|path| {
            (
                compute_module_prefix(
                    &path.to_string_lossy(),
                    &ctx.project_root,
                    &ctx.module_prefix_overrides,
                ),
                path.clone(),
            )
        })
        .collect();
    // #8775: a generic library module can receive an exported adapter object
    // through a parameter without importing its defining module. Publish the
    // producer's exact immutable object/method facts to every codegen job so a
    // dynamic property call can select it with runtime identity + shape + live
    // closure guards. This is the object-literal analogue of the reverse-flow
    // short-spread registry above.
    let mut object_literal_method_candidates: std::collections::HashMap<
        String,
        Vec<perry_codegen::ObjectLiteralMethodCandidate>,
    > = std::collections::HashMap::new();
    for ((source_path, source_export_name), capability) in &exported_object_literals {
        // Structural construction facts use the layout/slot/callee route,
        // not the older global-identity + key-probe candidate route.
        if capability.final_shape.is_some() {
            continue;
        }
        let source_prefix =
            compute_module_prefix(source_path, &ctx.project_root, &ctx.module_prefix_overrides);
        for method in &capability.methods {
            object_literal_method_candidates
                .entry(method.name.clone())
                .or_default()
                .push(perry_codegen::ObjectLiteralMethodCandidate {
                    class_id: capability.class_id,
                    source_prefix: source_prefix.clone(),
                    source_export_name: source_export_name.clone(),
                    source_global_id: capability.global_id,
                    shape_id_global: capability.shape_id_global.clone(),
                    method: method.clone(),
                });
        }
    }
    for candidates in object_literal_method_candidates.values_mut() {
        candidates.sort_unstable_by(|a, b| {
            a.source_prefix
                .cmp(&b.source_prefix)
                .then_with(|| a.source_global_id.cmp(&b.source_global_id))
                .then_with(|| a.method.field_index.cmp(&b.method.field_index))
                .then_with(|| a.method.func_id.cmp(&b.method.func_id))
        });
        candidates.dedup_by(|a, b| {
            a.source_prefix == b.source_prefix
                && a.source_global_id == b.source_global_id
                && a.method.field_index == b.method.field_index
                && a.method.func_id == b.method.func_id
        });
    }
    let object_literal_method_candidates = std::sync::Arc::new(object_literal_method_candidates);
    // Design GC_EFFECTS_AT_BUILD §4.4 (slice 4): the runtime provider set is
    // computed from HIR here, before codegen, and the link set (the
    // auto-optimize runtime/stdlib build or the prebuilt archives) is resolved
    // from it. Codegen does not add providers: every registry symbol a module
    // emits is checked against this set (`check_emitted_providers`), on a
    // fresh compile and on an object-cache hit alike. Order: HIR → features +
    // providers → link set → (GC effects table, slice 5) → codegen → link.
    //
    // Compiled-package code can call provider FFI without any matching
    // import in `ctx.native_module_imports` (Effect's `Stream` lowers to
    // `js_readable_stream_*`, Express's server to
    // `js_node_http_create_server`), so the import-driven flips alone miss
    // them; the HIR pass sees the native surfaces themselves.
    //
    // After this pass `ctx.needs_stdlib` is the one answer to "is
    // perry-stdlib linked", and codegen reads that same answer: the entry
    // prologue's `js_stdlib_init_dispatch`, the worker-entry registrations
    // and the cron arms of the event loop all exist because stdlib's symbols
    // are on the link line. A provider-only program (`new SQL()` from "bun",
    // an Effect `Stream`) links stdlib here, so it initializes it too;
    // otherwise its handle dispatchers stay unregistered.
    let program_providers = perry_codegen::providers::program_providers(
        ctx.native_modules.values(),
        &perry_codegen::providers::ProviderInputs {
            routing: &ctx.native_routing,
            entry_install_hooks: &native_provider_installs,
            uses_crypto_builtins: ctx.uses_crypto_builtins,
        },
    );
    for owner in &program_providers {
        use perry_codegen::ext_registry::OwnerKind;
        match *owner {
            OwnerKind::Stdlib { feature } => {
                // The auto-optimize layer (`build_optimized_libs`) rebuilds
                // perry-stdlib with only the features
                // `compute_required_features` derives from
                // `native_module_imports`; a provider reached without an
                // import adds its feature here so the rebuild includes the
                // providing module (#835/#846).
                ctx.needs_stdlib = true;
                if let Some(feat) = feature {
                    ctx.extra_stdlib_features.insert(feat);
                }
            }
            OwnerKind::WellKnown(key) => {
                // Inserting into native_module_imports flips the well-known
                // mechanism for this binding; `needs_stdlib` is what brings
                // the well-known libs onto the link line.
                ctx.native_module_imports.insert(key.to_string());
                ctx.needs_stdlib = true;
            }
        }
    }
    let program_providers = std::sync::Arc::new(program_providers);
    // A module the program links without importing it (`net` for a program
    // that reaches `child_process`, whose stdio pipes are net sockets:
    // `optimized_libs::well_known_iteration_set`) carries its own stdlib
    // requirement, as an import of it would (`perry_hir::requires_stdlib`):
    // perry-ext-net resolves against perry-stdlib (perry-ffi's promise shims,
    // the TLS client preflight).
    if optimized_libs::well_known_iteration_set(&ctx)
        .iter()
        .any(|module| perry_hir::requires_stdlib(module))
    {
        ctx.needs_stdlib = true;
    }

    // A standalone WASI build links against the wasm32 runtime after
    // codegen and has no native link set.
    #[cfg(feature = "target-wasi")]
    let native_link_set_skipped = target
        .as_deref()
        .is_some_and(|t| super::wasi_flavour::Flavour::from_target(t).is_some());
    #[cfg(not(feature = "target-wasi"))]
    let native_link_set_skipped = false;

    // Issue #76 — the wasmi host archive. A program that references
    // `WebAssembly.*` sets `ctx.needs_wasm_runtime` (feature_detect.rs);
    // `--enable-wasm-runtime` is an explicit override folded into the same
    // flag, so every downstream step (the `wasm-host` install, the host's
    // registration in the generated installer object, the library link and
    // the symbol-stub scan) treats both alike. `libperry_wasm_host.a` is built
    // with the runtime archives when perry is built; it is located here, never
    // built.
    if args.enable_wasm_runtime {
        ctx.needs_wasm_runtime = true;
    }
    let use_wasm_host = ctx.needs_wasm_runtime;
    let wasm_host_lib_resolved = if use_wasm_host && !native_link_set_skipped {
        find_wasm_host_library(target.as_deref())
    } else {
        None
    };

    // Link the prebuilt runtime/stdlib/wrapper archives; the installer
    // generated after codegen installs exactly the optional features this
    // program needs, and the linker drops the rest. `--no-auto-optimize` and
    // the legacy `--minimal-stdlib` are accepted no-ops: nothing is rebuilt.
    let _ = args.no_auto_optimize;
    let mut optimized_libs: Option<OptimizedLibs> = if native_link_set_skipped {
        None
    } else {
        Some(build_optimized_libs(
            &ctx,
            target.as_deref(),
            &compiled_features,
            format,
            verbose,
        ))
    };
    let component_host_lib = super::component_host::library(&ctx, target.as_deref())?;
    if let (Some(libs), Some(component)) = (&mut optimized_libs, &component_host_lib) {
        // Reuse the optional-archive path: symbol scanning, deduplication,
        // link grouping and cache fingerprints must all see this archive.
        libs.well_known_libs.push(component.clone());
    }
    // The runtime call-effect table, one per compilation (GC effects design
    // §4.3, slice 6): read from the sidecar of the archives the link set just
    // resolved, before codegen. Every module is lowered under it and its digest
    // is in each module's object-cache key. `--no-link` resolves the same set.
    let gc_effects = {
        use super::gc_effects_sidecar::{
            compilation_gc_effects, stdlib_on_link_line, EffectsLinkSet,
        };
        let link_set = if native_link_set_skipped {
            EffectsLinkSet::Undescribed("no native link set (WASI)")
        } else if ctx.needs_geisterhand {
            // Geisterhand builds its runtime with cargo after codegen.
            EffectsLinkSet::Undescribed("Geisterhand builds its runtime after codegen")
        } else if super::link::ui_lib_provides_runtime(ctx.needs_ui, target.as_deref()) {
            // The UI library's bundled runtime copy links, not the archive
            // a sidecar describes (a UI-lib sidecar is #12744).
            EffectsLinkSet::Undescribed("the UI library bundles the runtime that links")
        } else {
            EffectsLinkSet::Prebuilt {
                with_stdlib: stdlib_on_link_line(ctx.needs_stdlib, ctx.needs_ui, target.as_deref()),
            }
        };
        compilation_gc_effects(
            link_set,
            target.as_deref(),
            find_perry_workspace_root().is_some(),
            verbose,
        )?
    };
    let module_pool = rayon::ThreadPoolBuilder::new()
        .num_threads(module_jobs)
        .thread_name(|index| format!("perry-module-{index}"))
        .build()
        .map_err(|error| anyhow!("failed to create module codegen pool: {error}"))?;
    // One set for the program; every module's options share it.
    let program_deferred_module_prefixes: std::sync::Arc<std::collections::HashSet<String>> =
        std::sync::Arc::new(
            ctx.native_modules
                .iter()
                .filter(|(_, m)| m.init_kind != perry_hir::ModuleInitKind::Eager)
                .map(|(_, m)| sanitize_name(&m.name))
                .collect(),
        );
    // Reuse the exact import-route preparation in both passes. The contract
    // pass releases each module's metadata before visiting the next module;
    // the second pass prepares owned options before releasing the HIR graph.
    let module_options_env = module_options::ModuleOptionsEnv {
        all_module_export_origin_names: &all_module_export_origin_names,
        all_module_exports: &all_module_exports,
        all_type_aliases: &all_type_aliases,
        args: &args,
        bundled_extensions: &bundled_extensions,
        cjs_namespace_paths: &cjs_namespace_paths,
        class_canonical_path: &class_canonical_path,
        class_proven_this_methods: &class_proven_this_methods,
        class_proven_this_tower_methods: &class_proven_this_tower_methods,
        compiled_features: &compiled_features,
        ctx: &ctx,
        deferred_namespace_export_targets: &deferred_namespace_export_targets,
        deferred_readiness: &deferred_readiness,
        disable_buffer_fast_path,
        dyn_target_paths: &dyn_target_paths,
        entry_path: &entry_path,
        exported_async_funcs: &exported_async_funcs,
        exported_classes: &exported_classes,
        exported_enums: &exported_enums,
        exported_func_has_rest: &exported_func_has_rest,
        exported_func_param_counts: &exported_func_param_counts,
        exported_func_return_types: &exported_func_return_types,
        exported_func_synthetic_arguments: &exported_func_synthetic_arguments,
        exported_object_literals: &exported_object_literals,
        exported_return_shapes: &exported_return_shapes,
        exported_var_names: &exported_var_names,
        ffi_functions: &ffi_functions,
        gc_effects: &gc_effects,
        i18n_snapshot: &i18n_snapshot,
        js_module_specifiers: &js_module_specifiers,
        namespace_reexport_targets: &namespace_reexport_targets,
        native_module_paths_by_prefix: &native_module_paths_by_prefix,
        native_provider_installs: &native_provider_installs,
        non_entry_module_names: &non_entry_module_names,
        object_literal_method_candidates: &object_literal_method_candidates,
        opt_report_format,
        per_module_dyn_import_targets: &per_module_dyn_import_targets,
        per_module_namespace_entries: &per_module_namespace_entries,
        program_deferred_module_prefixes: &program_deferred_module_prefixes,
        program_has_thread_agents,
        program_has_worker,
        program_is_synchronous,
        target: &target,
        thread_literal_module_prefixes: &thread_literal_module_prefixes,
        verify_native_regions,
    };
    let prepare_module = |path: &PathBuf,
                          hir_module: &perry_hir::Module,
                          contracts_only: bool|
     -> Result<perry_codegen::CompileOptions, String> {
        module_options::prepare_module(&module_options_env, path, hir_module, contracts_only)
    };
    // Retain one compact edge/count per class, never every module's options.
    // Classless modules and context-free constructors need no import prepass.
    let mut constructor_contracts = perry_codegen::ConstructorContracts::default();
    for (path, module) in &ctx.native_modules {
        if module.classes.is_empty() {
            continue;
        }
        let prefix = compute_module_prefix(
            &path.to_string_lossy(),
            &ctx.project_root,
            &ctx.module_prefix_overrides,
        );
        if module
            .classes
            .iter()
            .all(|class| perry_codegen::context_free_ctor_param_count(class).is_some())
        {
            constructor_contracts.record(&prefix, module, &[]);
        } else {
            let opts = prepare_module(path, module, true).map_err(|error| anyhow!(error))?;
            constructor_contracts.record(&prefix, module, &opts.imported_classes);
        }
    }
    let constructor_contracts = constructor_contracts.resolve();
    // Object model case 2c: the program's static class families and global
    // key colouring, one value for every module (its digest keys the object
    // cache). `PERRY_LAYOUT_REPORT=1` prints the colouring's slot cost.
    // Re-exports have no HIR Import row. Use the driver's resolved graph,
    // including package/symlink identity, rather than reconstructing paths.
    let mut layout_reexports = std::collections::BTreeMap::new();
    for (path, module) in &ctx.native_modules {
        for export in &module.exports {
            let source = match export {
                perry_hir::Export::ReExport { source, .. }
                | perry_hir::Export::ExportAll { source }
                | perry_hir::Export::NamespaceReExport { source, .. } => source,
                _ => continue,
            };
            if let Some((resolved, _)) = resolve_import_with_context(source, path, &ctx) {
                layout_reexports.insert(
                    (path.to_string_lossy().into_owned(), source.clone()),
                    resolved.to_string_lossy().into_owned(),
                );
            }
        }
    }
    let program_layouts = std::sync::Arc::new(perry_codegen::layout_families::compute(
        ctx.native_modules
            .iter()
            .map(|(path, m)| (path.to_str().expect("module path"), m)),
        args.output_type == "executable",
        &layout_reexports,
    ));
    // Design step 4 (DESIGN 7.2): link-time ShapeIds. Collect the content of
    // every class birth each module's string pool will mint — from codegen's
    // own derivation, run on the options the module's codegen gets — and
    // assign each distinct content one id in the static band, probing on
    // collision. A module then embeds the ids of its own contents; nothing
    // is keyed by class name.
    let static_shape_started = Instant::now();
    // The whole-program steps between the front end and module codegen can
    // run for minutes on a large graph. Each names itself when it starts and
    // ends, with its time and resident memory, so a stalled or growing step
    // shows in the log.
    let program_step = |label: &str, started: Option<Instant>| {
        if !codegen_progress_enabled {
            return;
        }
        let resident = perry_codegen::workers::resident_bytes()
            .map(|(rss, _)| format!(" (resident {:.0} MiB)", rss as f64 / 1_048_576.0))
            .unwrap_or_default();
        match started {
            None => eprintln!("[perry] codegen: {label}{resident}"),
            Some(started) => eprintln!(
                "[perry] codegen: {label} done in {:.1}s{resident}",
                started.elapsed().as_secs_f64()
            ),
        }
    };
    // I32 at rest (PR C): the facts run before the births pre-pass, whose
    // class birth contents carry the I32 field lanes the facts admit
    // (`perry_codegen` `expr::rest_fields`), so a module's mint and the
    // program's static ids name the same contents.
    // wpfacts (whole-program invariance facts, slice 1): one more
    // whole-program pre-pass over the final HIR. It removes no check yet:
    // each module's codegen gets only the digest of the facts it can observe
    // (object-cache key) and, in a contract build, the claims section the
    // runtime checks. See `program_facts.rs` for the knobs.
    program_step("births pre-pass", None);
    // ACCBUILD3: a proven accessor site calls the holder's accessor by the
    // symbol its own module emits, named from the holder's module and class.
    // ONCHANGE3: the same for a proven method call's body entry.
    let accessor_symbol = |holder: &str,
                           class_id: u32,
                           func: u32,
                           key: &str,
                           member: super::program_facts::Member| {
        use super::program_facts::Member;
        let hir = ctx.native_modules.get(&PathBuf::from(holder))?;
        let prefix = compute_module_prefix(holder, &ctx.project_root, &ctx.module_prefix_overrides);
        match member {
            Member::Method => {
                super::program_facts::method_symbol_in(hir, &prefix, class_id, func, key)
            }
            Member::Get | Member::Set => super::program_facts::accessor_symbol_in(
                hir,
                &prefix,
                class_id,
                func,
                key,
                member == Member::Set,
            )
            .map(|s| (s, perry_codegen::DirectAbi::default())),
        }
    };
    let descriptor_inputs = std::sync::Mutex::new(Vec::new());
    let module_births: Vec<(&PathBuf, Vec<perry_codegen::ModuleBirth>)> = module_pool
        .install(|| {
            ctx.native_modules
                .par_iter()
                .map(|(path, hir_module)| -> Result<_, String> {
                    let mut opts = prepare_module(path, hir_module, false)?;
                    constructor_contracts.apply(
                        &compute_module_prefix(
                            &path.to_string_lossy(),
                            &ctx.project_root,
                            &ctx.module_prefix_overrides,
                        ),
                        hir_module,
                        &mut opts,
                    );
                    opts.program_layouts = std::sync::Arc::clone(&program_layouts);
                    opts.program_facts =
                        super::program_facts::view_for(&program_facts, path, &accessor_symbol);
                    std::sync::Arc::make_mut(&mut opts.program_facts.elision).namespace_pair_arms =
                        ctx.patched_builtins.namespace_pairs_by_verdict();
                    let births = perry_codegen::module_birth_shapes(hir_module, opts)
                        .map_err(|e| format!("{}: {e:#}", path.display()))?;
                    descriptor_inputs
                        .lock()
                        .unwrap()
                        .extend(perry_codegen::layout_ordinals::take_module_layout_inputs());
                    Ok((path, births))
                })
                .collect::<Result<Vec<_>, String>>()
        })
        .map_err(|error| anyhow!(error))?;
    program_step("births pre-pass", Some(static_shape_started));
    let static_shape_ids = perry_codegen::assign_static_shape_ids(
        module_births
            .iter()
            .flat_map(|(_, b)| b.iter().map(|m| &m.shape))
            .chain(
                exported_object_literals
                    .values()
                    .filter_map(|c| c.final_shape.as_ref()),
            ),
    );
    let mut ordinal_inputs = descriptor_inputs.into_inner().unwrap();
    ordinal_inputs.extend(
        static_shape_ids
            .iter()
            .map(|(shape, id)| perry_codegen::layout_ordinals::identity_input(shape, *id)),
    );
    let program_layout_ordinals = std::sync::Arc::new(
        perry_codegen::ProgramLayoutOrdinals::assign(
            perry_codegen::layout_ordinals::native_inputs(),
            ordinal_inputs,
        )
        .map_err(|error| anyhow!(error))?,
    );
    // Completed guard facts stay separate from class allocation suppliers.
    // Include a foreign class's final content in an importer's cache inputs,
    // so warm guards cannot retain an older body/rep/id assignment.
    let mut class_final_shapes: BTreeMap<u32, Vec<(perry_codegen::BirthShape, u32)>> =
        BTreeMap::new();
    for (shape, &id) in &static_shape_ids {
        if let perry_codegen::BirthProto::Class(cid)
        | perry_codegen::BirthProto::Prototype(cid, _) = shape.proto
        {
            if shape.is_completed() {
                class_final_shapes
                    .entry(cid)
                    .or_default()
                    .push((shape.clone(), id));
            }
        }
    }
    // Decision 16: each class's id as its DEFINING module assigns it. Every
    // module gets the slice it can name (its classes and stubs, plus the
    // producer classes of its short-spread candidates); the slice is in its
    // object-cache key.
    let program_class_shape_ids = perry_codegen::ProgramClassShapeIds::from_births(
        module_births.iter().flat_map(|(_, b)| b),
        &static_shape_ids,
    );
    let mut realm_reach = ctx.realm_reach.clone();
    for module in ctx.native_modules.values() {
        perry_hir::realm_reach::scan_lowered(
            module,
            perry_codegen::realm_manifest::REALM,
            &mut realm_reach,
        );
    }
    realm_reach.program_signals(&ctx.patched_builtins);
    // Test-only input of the realm-diff gate (DESIGN §3.2, "The R-restricted
    // realm-diff gate"; scripts/realm_diff_gate.py): R becomes exactly the
    // file's names with top dropped, so the dumper, which reflects over
    // globalThis, is built with a partial image; the close below applies the
    // birth relation. A top program's own names are not kept (a top scan is
    // already closed to the whole catalog). Inert when unset; the line it
    // prints lets the gate assert the input took effect, and the gate checks
    // that the closed R equals the file. The cache keys hash the path
    // (compile_env), not the file, so the gate compiles with PERRY_NO_CACHE.
    if let Some(path) = std::env::var_os("PERRY_REALM_REACH_NAMES") {
        let text = std::fs::read_to_string(&path)
            .map_err(|e| anyhow::anyhow!("PERRY_REALM_REACH_NAMES {path:?}: {e}"))?;
        let names: Vec<String> = serde_json::from_str::<serde_json::Value>(&text)
            .ok()
            .and_then(|v| serde_json::from_value(v.get("names")?.clone()).ok())
            .ok_or_else(|| {
                anyhow::anyhow!("PERRY_REALM_REACH_NAMES {path:?}: expected {{\"names\": [...]}}")
            })?;
        eprintln!(
            "[realm-reach-names] {} {}",
            path.to_string_lossy(),
            names.len()
        );
        realm_reach.restrict_to(names);
    }
    realm_reach.close(perry_codegen::realm_manifest::REALM);
    if std::env::var("PERRY_REALM_REACH").is_ok_and(|v| v == "1") {
        let reasons: Vec<_> = realm_reach.top.iter().map(|r| r.reason()).collect();
        eprintln!(
            "[realm-reach] {}/{} top={:?}",
            realm_reach.names.len(),
            perry_codegen::realm_manifest::REALM.len(),
            reasons
        );
        eprintln!(
            "[realm-reach-json] {}",
            serde_json::json!({
                "names": realm_reach.names, "top": reasons,
                "full": perry_codegen::realm_manifest::REALM.len()
            })
        );
    }
    // R drives the entry module's realm emission (WRT3p-A1: the runtime
    // layouts' descriptors and key lists).
    let realm_reach = std::sync::Arc::new(realm_reach);
    let reach_report = super::reach_report::start(&ctx, args.output_type != "executable")?;
    let source_need = super::source_need::start(need, &dropped_source, source_need_seconds)?;
    // fninfer (decision 140): per-function inferred signatures over the
    // final HIR. Measurement dump only (`PERRY_FNINFER_DUMP=<path>`).
    super::fn_infer::dump(&ctx.native_modules);
    #[allow(clippy::type_complexity)]
    let static_shape_ids_by_module: HashMap<
        PathBuf,
        (Vec<(perry_codegen::BirthShape, u32)>, BTreeSet<u32>),
    > = module_births
        .into_iter()
        .map(|(path, births)| {
            let class_ids: BTreeSet<u32> = births.iter().map(|b| b.class_id).collect();
            let mut ids: Vec<(perry_codegen::BirthShape, u32)> = births
                .into_iter()
                .filter_map(|b| static_shape_ids.get(&b.shape).map(|&id| (b.shape, id)))
                .collect();
            ids.sort();
            ids.dedup();
            (path.clone(), (ids, class_ids))
        })
        .collect();
    let static_shape_ids_by_module = {
        let mut module_seeds = static_shape_ids_by_module;
        // Complete seed inputs before options are frozen and import inputs released.
        for (path, (ids, _)) in &mut module_seeds {
            let module = ctx.native_modules.get(path).expect("birth module");
            let imports = prepare_module(path, module, true).map_err(|error| anyhow!(error))?;
            for object in imports
                .imported_classes
                .iter()
                .filter_map(|class| class.object_literal.as_ref())
            {
                if let Some(shape) = &object.final_shape {
                    if let Some(id) = static_shape_ids.get(shape) {
                        ids.push((shape.clone(), *id));
                    }
                }
            }
            ids.sort();
            ids.dedup();
        }
        module_seeds
    };
    if std::env::var_os("PERRY_STATIC_SHAPE_IDS_REPORT").is_some() {
        let literal = static_shape_ids
            .keys()
            .filter(|b| b.proto == perry_codegen::BirthProto::Literal)
            .count();
        let typed = static_shape_ids
            .keys()
            .filter(|b| b.typed.is_some())
            .count();
        eprintln!(
            "perry: static shape ids: {} contents ({} literal, {} typed), {} distinct ids, {:.1} ms",
            static_shape_ids.len(),
            literal,
            typed,
            static_shape_ids.values().collect::<HashSet<_>>().len(),
            static_shape_started.elapsed().as_secs_f64() * 1000.0
        );
    }
    // Design step 4: the program's static shape seed set — every seedable
    // static id some module's guards embed — collected from each module's
    // codegen (or its cache sidecar on a hit) and linked as one seed unit.
    let program_static_seeds: std::sync::Mutex<BTreeMap<u32, perry_codegen::BirthShape>> =
        std::sync::Mutex::new(BTreeMap::new());
    // Finish cross-module option preparation while the complete HIR graph is
    // available. Jobs then own their input, so lowering can release each HIR
    // before LLVM starts. The link phase needs only names and export metadata.
    let options_started = Instant::now();
    program_step("module options", None);
    // A module's static shape ids and class shape slice are taken when its
    // job starts, not here: the slice includes the producer classes of every
    // short-spread candidate, so prepared for all modules at once it held
    // the program's class shapes once per module.
    let slice_shape_ids = |path: &PathBuf, opts: &mut perry_codegen::CompileOptions| {
        opts.program_layout_ordinals = std::sync::Arc::clone(&program_layout_ordinals);
        if let Some((ids, class_ids)) = static_shape_ids_by_module.get(path) {
            opts.static_shape_ids = ids.clone();
            for cid in class_ids.iter() {
                if let Some(finals) = class_final_shapes.get(cid) {
                    opts.static_shape_ids.extend(finals.iter().cloned());
                }
            }
            opts.static_shape_ids.sort();
            opts.static_shape_ids.dedup();
            opts.program_class_shape_ids =
                program_class_shape_ids.restricted_to(class_ids.iter().copied());
        }
    };
    let prepared_options: Vec<_> = module_pool.install(|| {
        codegen_modules
            .par_iter()
            .map(|path| {
                let hir_module = &ctx.native_modules[path];
                let mut opts = prepare_module(path, hir_module, false)?;
                constructor_contracts.apply(
                    &compute_module_prefix(
                        &path.to_string_lossy(),
                        &ctx.project_root,
                        &ctx.module_prefix_overrides,
                    ),
                    hir_module,
                    &mut opts,
                );
                opts.program_facts =
                    super::program_facts::view_for(&program_facts, path, &accessor_symbol);
                opts.program_facts.dynamic_code_reach =
                    ctx.patched_builtins.dynamic_code_reach.clone();
                std::sync::Arc::make_mut(&mut opts.program_facts.elision).dynamic_code_reach =
                    ctx.patched_builtins.dynamic_code_reach.clone();
                std::sync::Arc::make_mut(&mut opts.program_facts.elision).namespace_pair_arms =
                    ctx.patched_builtins.namespace_pairs_by_verdict();
                opts.program_layouts = std::sync::Arc::clone(&program_layouts);
                if opts.is_entry_module {
                    opts.program_facts.realm_reach = Some(std::sync::Arc::clone(&realm_reach));
                }
                Ok::<_, String>(opts)
            })
            .collect::<Vec<_>>()
    });
    program_step("module options", Some(options_started));
    // `family_reach`, for the generated installer below.
    let family_live = crate::commands::stdlib_installs::family_live(program_facts.as_deref());
    // Per-module options now own the facts needed by lowering. Release the
    // program's preparation inputs before any LLVM worker starts.
    drop((
        exported_classes,
        exported_return_shapes,
        class_canonical_path,
        exported_object_literals,
        program_facts,
        std::sync::Arc::clone(&program_layouts),
        constructor_contracts,
        static_shape_ids,
        object_literal_method_candidates,
    ));
    let mut owned_modules = std::mem::take(&mut ctx.native_modules);
    for (path, module) in &owned_modules {
        let mut link_module = perry_hir::Module::new(module.name.clone());
        link_module.exports = module.exports.clone();
        link_module.exported_functions = module.exported_functions.clone();
        ctx.native_modules.insert(path.clone(), link_module);
    }
    let module_inputs: Vec<_> = codegen_modules
        .iter()
        .zip(prepared_options)
        .map(|(path, opts)| {
            std::sync::Mutex::new(Some((
                owned_modules
                    .remove(path)
                    .expect("scheduled module owns its HIR"),
                opts,
            )))
        })
        .collect();
    drop(owned_modules);
    let compile_module_job = |path: &PathBuf,
                              owned_hir: perry_hir::Module,
                              opts: Result<perry_codegen::CompileOptions, String>|
     -> Result<NativeObjectArtifact, String> {
        let hir_module = &owned_hir;
        let module_name = hir_module.name.clone();
        let _completion = ModuleCodegenCompletion {
            completed: &codegen_modules_completed,
            total: total_codegen_modules,
            started: codegen_started,
            enabled: codegen_progress_enabled,
        };
        // Compile this module to LLVM IR (or .ll text in bitcode-link mode).
        // Linking builds return an artifact for the linker. `--no-link`
        // writes each cold object in this worker as soon as it is ready so
        // a large graph does not retain every object byte until all module
        // jobs finish.
        let codegen_index = codegen_modules_started.fetch_add(1, Ordering::Relaxed) + 1;
        progress.record(ProgressSnapshot {
            stage: "codegen",
            module_path: Some(path),
            module_name: Some(&hir_module.name),
            visited: Some(codegen_index),
            total: Some(total_codegen_modules),
            collected: Some(total_codegen_modules),
            ..Default::default()
        });
        let opts = opts?;
        // V2.2 + #686 object cache lookup. The key hashes every
        // codegen-affecting field of `opts` together with this
        // module's post-transform HIR fingerprint and the perry
        // version. A hit returns the exact `.o` bytes we emitted
        // the last time opts + HIR were identical — cross-run bit
        // identity, not just semantic equivalence.
        //
        // The HIR fingerprint is computed inside this rayon job
        // (paralelizes the cost across modules and avoids an extra
        // serial O(modules) pass). Crucially, every HIR-mutating
        // pass (inline_functions, unroll_static_loops, prop_cse,
        // inline_finally_into_returns, transform_async_to_generator,
        // transform_generators per-module; transform_js_imports,
        // fix_local_native_instances, fix_cross_module_native_instances,
        // monomorphize_module, perry_codegen_arkts::emit_index_ets,
        // perry_transform::i18n::apply_i18n, fix_imported_enums
        // cross-module) has already run by the time we get here, so
        // the hash captures the exact tree that `compile_module`
        // will consume. `compile_module` takes `&Module` (shared
        // reference) — see crates/perry-codegen/src/codegen.rs:388 —
        // so it cannot mutate the HIR after the hash is taken.
        let (cache_key, hir_hash_for_diag) = if object_cache.is_enabled() {
            let hir_hash = perry_hir::stable_hash::hash_module(hir_module);
            let mut object_hash = super::defines::object_hash(hir_hash, &ctx.expression_defines);
            // `--source-root` also changes the path keys codegen interns for
            // dynamic imports and workers, which the HIR hash does not see.
            if let Some(remap) = perry_hir::source_remap::fingerprint() {
                use std::hash::{Hash, Hasher};
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                object_hash.hash(&mut hasher);
                remap.hash(&mut hasher);
                object_hash = hasher.finish();
            }
            (
                Some(compute_object_cache_key(&opts, object_hash, perry_version)),
                Some(hir_hash),
            )
        } else {
            (None, None)
        };
        let obj_name = native_object_file_stem(&hir_module.name);
        let ext = "o";
        // #7167: on `--no-link` the emitted object is the product, so it
        // is written where `-o` points (verbatim, for the single-module
        // case) rather than into a temp directory nobody deletes. When
        // linking, `object_output_dir` is the staging dir and the two
        // agree.
        let obj_path = if args.no_link {
            no_link_destination.artifact_path(&obj_name, ext)
        } else {
            object_output_dir.join(format!("{}.{}", obj_name, ext))
        };

        if let Some((key, cached_path, ffi_symbols, seeds)) = cache_key.and_then(|k| {
            object_cache
                .lookup_path_with_ffi(k)
                .map(|(p, s, seeds)| (k, p, s, seeds))
        }) {
            let cached_symbols: Vec<&str> = ffi_symbols.iter().map(String::as_str).collect();
            validate_module_ffi_symbols(
                &ctx.native_routing,
                &hir_module.name,
                "cached",
                &cached_symbols,
            )?;
            // Design step 4: a hit replays the module's static shape
            // seeds exactly as the skipped codegen reported them, so the
            // seed unit is the same cold and warm. A sidecar that does not
            // decode was already a miss in the lookup, so a hit never drops
            // a seed.
            program_static_seeds
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .extend(seeds);
            // #6439: a hit skips `compile_module`, so the manifest stored
            // beside the `.o` stands in for its emissions and is checked
            // against the providers computed from HIR, exactly as a fresh
            // compile is: the same source links (or is refused) the same
            // way cold and warm.
            check_module_providers(&program_providers, &hir_module.name, &cached_symbols)?;
            // #7167: `-o` must name the same file whether the object cache
            // was warm or cold. A linking compile can hand the linker the
            // cache path directly — the bytes are the bytes and nothing
            // else looks at them — but `--no-link` promised the user a file
            // at `-o`, so a hit has to materialise one there too. Copy
            // rather than hand back the cache path: the cache entry is
            // shared with every other build and must not become an output
            // the user may overwrite or delete.
            let hit_path = if args.no_link {
                fs::copy(&cached_path, &obj_path).map_err(|e| {
                    format!(
                        "failed to write cached object to {}: {}",
                        obj_path.display(),
                        e
                    )
                })?;
                obj_path
            } else {
                cached_path
            };
            return Ok(NativeObjectArtifact {
                path: hit_path,
                bytes: None,
                fingerprint: format!("cache:{:016x}", key),
                cleanup_after_link: false,
                // The *cache* was reused either way — that is what the
                // hit/miss stats and the `--keep-intermediates` exemption
                // are about. The label printed below keys on whether the
                // path we are reporting is the cache's or the user's.
                reused_cache_path: true,
                stored_cache_path: false,
            });
        }

        // PERRY_DEV_VERBOSE=1: report the per-module HIR + cache key on
        // every miss, so a user can diff hashes between builds and answer
        // "why didn't my cosmetic edit hit?" (#686 acceptance criterion).
        if let (Some(k), Some(hh)) = (cache_key, hir_hash_for_diag) {
            if std::env::var("PERRY_DEV_VERBOSE").as_deref() == Ok("1") {
                eprintln!(
                    "  • cache miss: {} hir={:016x} key={:016x}",
                    hir_module.name, hh, k
                );
            }
            // PERRY_CACHE_DEBUG_HIR=1: also dump the post-transform HIR of
            // misses to <cache_dir>/debug/<key>.txt so a user can diff two
            // miss-dumps and see exactly what differed. Best-effort — IO
            // errors never fail the build.
            if std::env::var("PERRY_CACHE_DEBUG_HIR").as_deref() == Ok("1") {
                let dump_dir = ctx.cache_dir.join("debug");
                if std::fs::create_dir_all(&dump_dir).is_ok() {
                    let dump_path = dump_dir.join(format!("{:016x}.txt", k));
                    let _ = std::fs::write(
                            &dump_path,
                            format!(
                                "module: {}\npath: {}\nhir_hash: {:016x}\ncache_key: {:016x}\n\n{:#?}\n",
                                hir_module.name,
                                path.display(),
                                hh,
                                k,
                                hir_module,
                            ),
                        );
                }
            }
        }
        progress.heartbeat(ProgressSnapshot {
            stage: "codegen",
            module_path: Some(path),
            module_name: Some(&hir_module.name),
            visited: Some(codegen_index),
            total: Some(total_codegen_modules),
            collected: Some(total_codegen_modules),
            ..Default::default()
        });
        // #6439: capture which ext_registry FFI symbols this module's
        // codegen emits, so the manifest stored beside the `.o` can
        // replay them on a later cache hit. Scoped tightly around
        // `compile_module` — `perry-codegen` uses no rayon, so
        // everything recorded on this worker thread between these two
        // calls belongs to this module and nothing else.
        perry_codegen::ext_registry::begin_module_capture();
        let compiled = if let Some(session) = &typed_feedback {
            let result = super::typed_feedback_profile::compile(
                session,
                hir_module,
                opts,
                path,
                perry_version,
            );
            drop(owned_hir);
            result
        } else {
            let unit_cache_dir = cache_key.map(|key| {
                ctx.cache_dir
                    .join("codegen-units-v1")
                    .join(cache_target_dir)
                    .join(format!("{key:016x}"))
            });
            perry_codegen::unit_cache::with_module_cache(unit_cache_dir, || {
                perry_codegen::compile_module_owned(owned_hir, opts)
            })
        };
        let module_static_seeds = perry_codegen::take_module_static_seeds();
        let object_code = compiled.map_err(|e| {
            perry_codegen::ext_registry::take_module_capture();
            format!(
                "Error compiling module '{}' ({}) with --backend llvm: {:#}",
                module_name,
                path.display(),
                e
            )
        })?;
        let emitted_ffi_symbols = perry_codegen::ext_registry::take_module_capture();
        check_module_providers(&program_providers, &module_name, &emitted_ffi_symbols)?;
        validate_module_ffi_symbols(
            &ctx.native_routing,
            &module_name,
            "compiled",
            &emitted_ffi_symbols,
        )?;
        program_static_seeds
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .extend(module_static_seeds.iter().cloned());
        let object_fingerprint = cache_key
            .map(|k| format!("cache:{:016x}", k))
            .unwrap_or_else(|| format!("bytes:{:016x}", djb2_hash(&object_code)));
        if let Some(cached_path) = cache_key.and_then(|k| {
            // Manifest first: a `.o` visible without its manifest reads
            // as a miss to a concurrent build (correct, just a wasted
            // recompile), whereas the reverse ordering can never mislead.
            object_cache.store_ffi_manifest(k, &emitted_ffi_symbols);
            // Seeds the sidecar cannot replay exactly leave no entry: the
            // next build recompiles this module instead of linking another
            // seed set.
            object_cache
                .store_static_seeds(k, &module_static_seeds)
                .then(|| object_cache.store_and_get_path(k, &object_code))
                .flatten()
        }) {
            // #7167: handing back the cache path saves a copy for a
            // compile that is going to *link* — the linker is the only
            // reader and the bytes are the bytes. `--no-link` promised the
            // user a file at `-o`, so it keeps the store (a later build
            // still hits) but falls through to write the object it just
            // produced to the destination. Otherwise `-o` would be honoured
            // only with the cache disabled, which is the cache-warmth
            // dependence this destination rule exists to avoid.
            if !args.no_link {
                return Ok(NativeObjectArtifact {
                    path: cached_path,
                    bytes: None,
                    fingerprint: object_fingerprint,
                    cleanup_after_link: false,
                    reused_cache_path: false,
                    stored_cache_path: true,
                });
            }
        }
        // A no-link build's object is the final product. Flush it from the
        // module worker instead of collecting its bytes in
        // `compile_results`: multi-thousand-module graphs otherwise hold
        // gigabytes of completed objects at once and can exhaust host
        // commit before the deferred parallel-write phase begins. Module
        // destinations are unique, so the existing codegen pool already
        // provides safe parallel I/O here.
        if args.no_link {
            fs::write(&obj_path, &object_code).map_err(|e| {
                format!("failed to write object file {}: {}", obj_path.display(), e)
            })?;
            return Ok(NativeObjectArtifact {
                path: obj_path,
                bytes: None,
                fingerprint: object_fingerprint,
                cleanup_after_link: false,
                reused_cache_path: false,
                stored_cache_path: false,
            });
        }
        Ok(NativeObjectArtifact {
            path: obj_path,
            bytes: Some(object_code),
            fingerprint: object_fingerprint,
            cleanup_after_link: true,
            reused_cache_path: false,
            stored_cache_path: false,
        })
    };
    let compile_results: Vec<Result<NativeObjectArtifact, String>> =
        super::module_schedule::run_module_jobs(
            &module_pool,
            module_jobs,
            &codegen_budget,
            &module_start_order,
            &module_memory_estimates,
            |index| {
                let path = &codegen_modules[index];
                let (hir_module, mut opts) = module_inputs[index]
                    .lock()
                    .expect("module input poisoned")
                    .take()
                    .expect("module job runs exactly once");
                if let Ok(opts) = &mut opts {
                    slice_shape_ids(path, opts);
                }
                let module_name = hir_module.name.clone();
                let callable_count = module_codegen_callable_count(&hir_module);
                let memory_trace = perry_codegen::workers::memory_trace_enabled();
                let resident_before = if memory_trace {
                    perry_codegen::workers::reset_peak_resident();
                    perry_codegen::workers::resident_bytes()
                } else {
                    None
                };
                let started = Instant::now();
                let result = perry_codegen::workers::with_budget(&codegen_budget, || {
                    compile_module_job(path, hir_module, opts)
                });
                if std::env::var("PERRY_CODEGEN_UNIT_TIMINGS").is_ok() || memory_trace {
                    let mib = |bytes: u64| bytes as f64 / 1_048_576.0;
                    let peak = resident_before
                        .zip(perry_codegen::workers::resident_bytes())
                        .map(|((rss, _), (_, hwm))| {
                            format!(
                                "; resident {:.0} MiB before, peak +{:.0} MiB",
                                mib(rss),
                                mib(hwm.saturating_sub(rss))
                            )
                        })
                        .unwrap_or_default();
                    eprintln!(
                        "[perry] codegen: module job {} finished in {:.2}s (source {} bytes, {} callables, estimate {:.0} MiB{peak})",
                        module_name,
                        started.elapsed().as_secs_f64(),
                        fs::metadata(path).map(|m| m.len()).unwrap_or(0),
                        callable_count,
                        mib(module_memory_estimates[index]),
                    );
                }
                result
            },
        );

    // Tier 4.4 (v0.5.336): partition compile results, then write any retained
    // object files in parallel via rayon. No-link workers have already flushed
    // cold objects above to keep memory bounded; linking builds without an
    // object-cache path still arrive here as bytes. Errors from compilation
    // print in source order (preserved); successful writes' "Wrote ..."
    // messages print after all writes complete.
    let mut failed_modules: Vec<String> = Vec::new();
    let mut artifacts: Vec<NativeObjectArtifact> = Vec::new();
    // `run_module_jobs` returns one result per job in job order, so the
    // module of a failed job is `codegen_modules[index]`, whatever its error
    // says: a failure whose message names no module still fails that module
    // (an entry that failed this way used to link without its object).
    for (index, result) in compile_results.into_iter().enumerate() {
        match result {
            Ok(artifact) => artifacts.push(artifact),
            Err(msg) => {
                eprintln!("{}", msg);
                let name = ctx
                    .native_modules
                    .get(&codegen_modules[index])
                    .map(|module| module.name.clone())
                    .unwrap_or_else(|| codegen_modules[index].display().to_string());
                failed_modules.push(name);
            }
        }
    }

    // Parallel write phase. Returns one Result per write so we can
    // bail on the first I/O error after the par_iter finishes.

    let object_cache_paths_reused = artifacts
        .iter()
        .filter(|artifact| artifact.reused_cache_path)
        .count();
    let object_cache_paths_stored = artifacts
        .iter()
        .filter(|artifact| artifact.stored_cache_path)
        .count();
    let object_temp_writes = artifacts
        .iter()
        .filter(|artifact| artifact.bytes.is_some())
        .count();
    let object_bytes_materialized: usize = artifacts
        .iter()
        .map(NativeObjectArtifact::materialized_bytes)
        .sum();

    let write_results: Vec<Result<(), (PathBuf, std::io::Error)>> = artifacts
        .par_iter()
        .filter_map(|artifact| {
            artifact.bytes.as_ref().map(|bytes| {
                fs::write(&artifact.path, bytes).map_err(|err| (artifact.path.clone(), err))
            })
        })
        .collect();

    // Bail on first write failure (I/O errors are usually disk-full /
    // permission, not per-file recoverable).
    for r in write_results {
        if let Err((path, e)) = r {
            return Err(anyhow!(
                "failed to write object file {}: {}",
                path.display(),
                e
            ));
        }
    }

    // Sequential print + obj_paths collection (output grouped, source
    // order preserved).
    let mut obj_fingerprints: Vec<Option<String>> = Vec::new();
    for artifact in artifacts {
        match format {
            OutputFormat::Text => {
                // #7167: on `--no-link` a cache hit is copied out to `-o`, so
                // the path being reported is a file this compile wrote, not
                // the cache entry. Say so — "Reused cached object" would name
                // a path the caller cannot treat as its output, and the census
                // harness's `_written_objects` (which scrapes exactly these
                // lines) would see no objects at all from a warm cache.
                let label = if artifact.reused_cache_path && !args.no_link {
                    "Reused cached object"
                } else if artifact.stored_cache_path {
                    "Stored cached object"
                } else if artifact.path.extension().and_then(|e| e.to_str()) == Some("ll") {
                    "Wrote LLVM IR"
                } else {
                    "Wrote object file"
                };
                // Linked builds can contain hundreds of implementation-level
                // object paths. The final executable is the user-facing
                // artifact; keep the per-object inventory for --verbose.
                // With --no-link the object/IR itself *is* the requested
                // output, so continue reporting it at normal verbosity.
                if verbose > 0 || args.no_link {
                    println!("{}: {}", label, artifact.path.display());
                }
            }
            OutputFormat::Json => {}
        }
        if artifact.cleanup_after_link {
            obj_cleanup_paths.push(artifact.path.clone());
        }
        obj_fingerprints.push(Some(artifact.fingerprint));
        obj_paths.push(artifact.path);
    }

    // Verbose codegen-cache stats. We print here (rather than in dev.rs
    // alongside the parse-cache line) only when `parse_cache` is `None`
    // — i.e. batch `perry compile` / `perry run` invocations. In the
    // `perry dev` hot path, `run_with_parse_cache` is called with a
    // `Some(cache)` and `dev.rs` prints both `parse cache:` and
    // `codegen cache:` lines together after we return, so printing here
    // would duplicate the codegen line. The env var matches the one
    // `perry dev` uses so a single `PERRY_DEV_VERBOSE=1` turns on cache
    // diagnostics everywhere.
    if parse_cache.is_none()
        && object_cache.is_enabled()
        && std::env::var("PERRY_DEV_VERBOSE").ok().as_deref() == Some("1")
    {
        let h = object_cache.hits();
        let m = object_cache.misses();
        let total = h + m;
        if total > 0 {
            eprintln!("  • codegen cache: {}/{} hit ({} miss)", h, total, m);
        }
    }

    link_stage::finish(link_stage::LinkInputs {
        args,
        build_cache_probe,
        build_cache_stats,
        bunfs_text_modules,
        compiled_features,
        component_host_lib,
        ctx,
        entry_path,
        explain_lowering,
        failed_modules,
        family_live,
        format,
        i18n_config,
        i18n_table,
        obj_cleanup_paths,
        obj_fingerprints,
        obj_paths,
        object_bytes_materialized,
        object_cache_paths_reused,
        object_cache_paths_stored,
        object_cache,
        object_output_dir,
        object_staging,
        object_temp_writes,
        opt_report_format,
        optimized_libs,
        program_layout_ordinals,
        program_layouts,
        program_static_seeds,
        project_root,
        reach_report,
        source_need,
        statepoint_report_format,
        target,
        typed_feedback,
        use_color,
        use_wasm_host,
        verbose,
        wasm_host_lib_resolved,
    })
}
