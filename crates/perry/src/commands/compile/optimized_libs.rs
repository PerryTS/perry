//! The runtime/stdlib/wrapper archives a program links (`OptimizedLibs`) and
//! the optional features its generated installer installs. perry links the
//! prebuilt archives and never builds them while compiling a program; the
//! driver (`build_optimized_libs`) only selects archives and installs.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::ffi::OsStr;
use std::path::PathBuf;

use super::CompilationContext;

mod driver;
mod features;
mod paths;
mod wrapper_libs;

pub(crate) use driver::build_optimized_libs;
pub(crate) use features::{
    auto_optimized_cross_features, gc_collector_diagnostics_requested, gc_diagnostics_requested,
    gc_instruments_requested, gc_trace_requested, hot_diag_requested,
    instrumented_variant_requested, links_perf_hooks, links_process_stdio, variant_archive_name,
};

pub(crate) use paths::android_global_dynamic_tls_rustflag;

#[cfg(test)]
mod tests;

// The `perry/ui` names the closed-DOM proof admits. Each lowers to a DOM import
// or a runtime binding that reaches no JSON parser and no pattern compiler.
#[cfg(feature = "target-wasi")]
const WEB_DOM_CONSTRUCTORS: &[&str] = &[
    "App",
    "VStack",
    "HStack",
    "Text",
    "Button",
    "State",
    "Spacer",
    "Divider",
    "Toggle",
    "Slider",
    "TextField",
    "Picker",
    "ProgressView",
    "Section",
    "ZStack",
    "ScrollView",
    "SecureField",
    "TextArea",
    "ImageSymbol",
    "VStackWithInsets",
    "HStackWithInsets",
    "LazyVStack",
    "NavStack",
    "SplitView",
    "ImageFile",
];
#[cfg(feature = "target-wasi")]
const WEB_DOM_FUNCTIONS: &[&str] = &[
    "stateOnChange",
    "stateBindTextNumeric",
    "stateBindTextfield",
    "stateBindVisibility",
    "textSetString",
    "textSetColor",
    "textSetFontFamily",
    "textSetFontSize",
    "textSetFontWeight",
    "widgetAddChild",
    "widgetSetBackgroundColor",
    "widgetSetBorderColor",
    "widgetSetBorderWidth",
    "setCornerRadius",
    "setPadding",
    "widgetSetEdgeInsets",
    "widgetSetEnabled",
    "widgetSetHidden",
    "widgetSetMaxWidth",
    "widgetSetOpacity",
    "widgetSetShadow",
    "widgetSetTooltip",
    "pickerAddItem",
    "scrollviewSetChild",
    "scrollViewSetChild",
    "widgetSetWidth",
    "widgetSetHeight",
    "widgetSetBackgroundGradient",
    "buttonSetBordered",
    "textSetDecoration",
    "widgetAddChildAt",
    "widgetRemoveChild",
    "widgetReorderChild",
    "widgetClearChildren",
    "widgetAddOverlay",
    "widgetSetOverlayFrame",
    "widgetMatchParentWidth",
    "widgetMatchParentHeight",
    "widgetSetHugging",
    "stackSetAlignment",
    "stackSetDistribution",
    "stackSetDetachesHidden",
    "splitViewAddChild",
    "navstackPush",
    "navstackPop",
    "lazyvstackUpdate",
    "lazyvstackSetRowHeight",
    "lazyvstackSetScrollEndCallback",
    "widgetAnimateOpacity",
    "widgetAnimatePosition",
    "widgetSetAccessibilityLabel",
    "widgetSetAccessibilityRole",
    "widgetSetAccessibilityValue",
    "widgetSetAccessibilityHint",
    "widgetSetAccessibilityHidden",
    "widgetSetAccessibilityIdentifier",
    "accessibilityAnnounce",
    "textSetSelectable",
    "textSetWraps",
    "textSetLetterSpacing",
    "textSetLineHeight",
    "textSetNumberOfLines",
    "textSetTextAlignment",
    "textfieldSetBorderless",
    "textfieldSetBackgroundColor",
    "textfieldSetTextColor",
    "textfieldSetFontSize",
    "buttonSetTitle",
    "buttonSetTextColor",
    "buttonSetContentTintColor",
    "buttonSetImage",
    "buttonSetImagePosition",
    "imageSetSize",
    "imageSetTint",
];

/// A closed DOM program can only render values and invoke its own callbacks.
/// An import check alone misses computed reads and calls inside those callbacks.
#[cfg(feature = "target-wasi")]
pub(super) fn web_dom_is_closed(ctx: &CompilationContext) -> bool {
    use perry_hir::{BinaryOp, Expr, ImportSpecifier, Module, ModuleKind, Stmt};

    fn body(module: &Module, stmts: &[Stmt], depth: usize) -> bool {
        stmts.iter().all(|stmt| match stmt {
            Stmt::Let { init: Some(e), .. } | Stmt::Expr(e) | Stmt::Return(Some(e), _) => {
                closed(module, e, depth)
            }
            _ => false,
        })
    }

    fn closed(module: &Module, expr: &Expr, depth: usize) -> bool {
        let Some(next) = depth.checked_sub(1) else {
            return false;
        };
        let child = |e: &Expr| closed(module, e, next);
        match expr {
            Expr::String(_)
            | Expr::Integer(_)
            | Expr::Number(_)
            | Expr::Bool(_)
            | Expr::LocalGet(_) => true,
            Expr::Array(items, _) => items.iter().all(child),
            // Coercion runs only the closed program's own methods.
            Expr::TemplateStringCoerce(operand) => child(operand),
            Expr::Binary {
                op: BinaryOp::Add | BinaryOp::Sub,
                left,
                right,
                ..
            } => child(left) && child(right),
            Expr::New {
                class_name, args, ..
            } => {
                module.classes.iter().any(|class| class.name == *class_name)
                    && args.iter().all(child)
            }
            Expr::NativeMethodCall {
                module,
                object,
                method,
                args,
                ..
            } => {
                module == "perry/ui"
                    && match object {
                        None => {
                            WEB_DOM_CONSTRUCTORS.contains(&method.as_str())
                                || WEB_DOM_FUNCTIONS.contains(&method.as_str())
                        }
                        Some(receiver) => {
                            matches!(method.as_str(), "value" | "set") && child(receiver)
                        }
                    }
                    && args.iter().all(child)
            }
            Expr::Closure {
                params,
                body: stmts,
                is_async: false,
                is_generator: false,
                ..
            } => {
                params
                    .iter()
                    .all(|p| p.default.is_none() && p.decorators.is_empty())
                    && body(module, stmts, next)
            }
            // Reactive Text lowers to an IIFE that subscribes a second closure.
            Expr::Call { callee, args, .. } => {
                matches!(callee.as_ref(), Expr::Closure { .. })
                    && child(callee)
                    && args.iter().all(child)
            }
            _ => false,
        }
    }

    if ctx.native_modules.len() != 1
        || !ctx.js_modules.is_empty()
        || !ctx.native_libraries.is_empty()
        || !ctx.native_module_imports.is_empty()
        || ctx.has_build_time_execution
        || ctx.global_object_escapes
        || !ctx.reached_by_run_time_key.is_empty()
        || ctx.uses_regex
        // P1 accepts extra objects outside the module graph. A map request
        // only observes the link and cannot add another producer.
        || !super::link::link_pad_args().is_empty()
        || super::link::extra_link_args()
            .iter()
            .any(|arg| !arg.starts_with("-Map="))
    {
        return false;
    }
    let module = ctx.native_modules.values().next().unwrap();
    !module.imports.is_empty()
        && module.imports.iter().all(|import| {
            import.source == "perry/ui"
                && import.is_native
                && import.module_kind == ModuleKind::NativeRust
                && !import.is_dynamic
                && !import.is_deferred
                && !import.is_dynamic_target
                && !import.is_deferred_require
                && !import.specifiers.is_empty()
                && import.specifiers.iter().all(|s| {
                    matches!(s, ImportSpecifier::Named { imported, .. }
                        if WEB_DOM_CONSTRUCTORS.contains(&imported.as_str())
                            || WEB_DOM_FUNCTIONS.contains(&imported.as_str()))
                })
        })
        && module.functions.is_empty()
        && module.extern_funcs.is_empty()
        && module.globals.is_empty()
        && module.exports.is_empty()
        && module.widgets.is_empty()
        && module.enums.is_empty()
        && module.classes.iter().all(|class| class.is_literal_shape())
        && !module.init.is_empty()
        && body(module, &module.init, 64)
}

pub struct OptimizedLibs {
    /// The prebuilt wrapper archives (#466 Phase 4), one per well-known native
    /// binding the program's routed modules link.
    pub well_known_libs: Vec<PathBuf>,
    /// Wrapper archives go before the stdlib, so their symbols satisfy the
    /// program's objects first (the stdlib also defines some of the Node
    /// binding symbols a wrapper replaces).
    pub prefer_well_known_before_stdlib: bool,
    /// Which stdlib feature installs the generated
    /// `perry_stdlib_feature_installer` calls (see `stdlib_installs.rs`).
    pub stdlib_installs: crate::commands::stdlib_installs::FeatureInstalls,
    /// Which runtime feature installs the generated installer calls; the
    /// runtime counterpart of `stdlib_installs`.
    pub runtime_installs: crate::commands::stdlib_installs::FeatureInstalls,
}

impl OptimizedLibs {
    pub(super) fn empty() -> Self {
        OptimizedLibs {
            well_known_libs: Vec::new(),
            prefer_well_known_before_stdlib: false,
            stdlib_installs: crate::commands::stdlib_installs::FeatureInstalls::Compiled,
            runtime_installs: crate::commands::stdlib_installs::FeatureInstalls::Compiled,
        }
    }
}

/// Whether the program reaches TLS: it imports `tls`, `https`, `http2` or
/// `http` (whose wrapper carries `https`), names perry's `upgradeToTLS`, or
/// may name any of them at run time (`getBuiltinModule`, dynamic code). Only
/// such a program links the TLS transport features and runs
/// `js_ext_net_tls_install`; a `net` or `child_process` program links no TLS.
pub(crate) fn reaches_tls(ctx: &CompilationContext) -> bool {
    ctx.uses_upgrade_to_tls
        || resolves_builtins_at_run_time(ctx)
        || ctx.native_module_imports.iter().any(|module| {
            matches!(
                module.strip_prefix("node:").unwrap_or(module),
                "tls" | "http" | "https" | "http2"
            )
        })
}

/// Whether the program installs the `dyn-eval` interpreter, whose source can
/// name anything the feature scan never saw.
pub(crate) fn installs_dyn_eval(ctx: &CompilationContext) -> bool {
    perry_hir::has_deferred_dynamic_code_sites()
        || ctx.native_module_imports.contains("vm")
        || ctx.uses_data_url_dynamic_import
}

/// Whether the program can name a builtin module by a run-time string: a
/// `process.getBuiltinModule` call the feature scan saw, a loader of
/// `node:module` used as a value, or interpreted source it cannot see.
pub(crate) fn resolves_builtins_at_run_time(ctx: &CompilationContext) -> bool {
    ctx.uses_get_builtin_module || ctx.loads_builtins_by_value || installs_dyn_eval(ctx)
}

/// Whether code the whole-program solve does not read can name builtin
/// members: an approved native addon with an open reach, or a builtin module
/// or interpreted source resolved at run time.
pub(crate) fn unseen_code_names_builtins(ctx: &CompilationContext) -> bool {
    ctx.native_addons_reach(perry_runtime_manifest::NodeApiReach::World)
        || resolves_builtins_at_run_time(ctx)
}

/// The modules whose wrapper install hooks the entry prologue calls: the
/// program's own imports, plus `net` for a `tls` import.
pub(crate) fn program_module_set(ctx: &CompilationContext) -> BTreeSet<String> {
    let mut iteration_set: BTreeSet<String> = ctx.native_module_imports.iter().cloned().collect();
    if let Ok(forced) = std::env::var("PERRY_FORCE_WELL_KNOWN") {
        for module in forced.split(|ch: char| ch == ',' || ch == ';' || ch.is_whitespace()) {
            let module = module.trim();
            if module.is_empty() {
                continue;
            }
            if super::well_known::lookup_well_known(module).is_some() {
                iteration_set.insert(module.strip_prefix("node:").unwrap_or(module).to_string());
            }
        }
    }
    // `node:tls` is served by perry-stdlib's TLS module over perry-ext-net's
    // sockets: `tls.connect` and every TLSSocket member are ext-net's, and an
    // `https` socket is such a TLSSocket. So a `tls` or `https` import routes
    // `net` too, whose install hook is what arms the TLS members.
    if iteration_set
        .iter()
        .any(|m| matches!(m.strip_prefix("node:").unwrap_or(m), "tls" | "https"))
    {
        iteration_set.insert("net".to_string());
    }
    iteration_set
}

/// The modules whose wrapper archives the program links: [`program_module_set`]
/// plus `net` when the program reaches `child_process`
/// (`CompilationContext::uses_child_process`; child_process is runtime-only,
/// so `native_module_imports` never lists it). A child process's stdio pipes are
/// `net.Socket`s, as in Node, so perry-ext-net is linked; its install hook is
/// not in the entry prologue (startup stays flat) but runs at the first spawn
/// that builds a pipe socket (perry-runtime `cp_pipe_socket`).
pub(crate) fn well_known_iteration_set(ctx: &CompilationContext) -> BTreeSet<String> {
    let mut iteration_set = program_module_set(ctx);
    if ctx.uses_child_process
        || iteration_set.iter().any(|m| {
            matches!(
                m.strip_prefix("node:").unwrap_or(m),
                "child_process" | "cluster"
            )
        })
    {
        iteration_set.insert("net".to_string());
    }
    iteration_set
}

/// Whether the well-known flip is on — i.e. `PERRY_DISABLE_WELL_KNOWN` unset.
pub(crate) fn well_known_flip_enabled() -> bool {
    std::env::var_os("PERRY_DISABLE_WELL_KNOWN").is_none()
}

/// Bindings whose wrapper crate is the ONLY implementation, so the flip routes
/// them even when PERRY_DISABLE_WELL_KNOWN=1 — disabling it reverts to
/// perry-stdlib's copies, and these have none. perry-stdlib's bundled `net`
/// (the other `js_net_socket_*` / `js_tls_connect`) and `ws` copies ran on
/// tokio sockets and were strict subsets of perry-ext-net / perry-ext-ws;
/// tokio lane L4 deleted them. perry-stdlib's `zlib.rs` is gone too (#12143):
/// its compression features link perry-ext-zlib itself. A `tls` import is
/// covered through `net`: `tls.connect` is perry-ext-net's, and its symbols
/// route to `net` (`perry_codegen::ext_registry`).
pub(crate) fn wrapper_is_sole_provider(module: &str) -> bool {
    matches!(
        module.strip_prefix("node:").unwrap_or(module),
        "net" | "perry/websocket" | "zlib"
    )
}

/// THE routing decision: which library serves each well-known native module
/// in this compile. Every binding in `well_known_bindings.toml` routes to its
/// wrapper crate normally; with PERRY_DISABLE_WELL_KNOWN=1 only the
/// [`wrapper_is_sole_provider`] ones do, and the rest are served by the
/// bundled runtime / stdlib. Computed once per compile
/// (`CompilationContext::native_routing`); codegen reads it for the install
/// symbols and wrapper calls it emits, and the linker for the stdlib features
/// and wrapper archives it links.
pub(crate) fn native_routing() -> perry_codegen::NativeRouting {
    let flip = well_known_flip_enabled();
    perry_codegen::NativeRouting::new(super::well_known::iter_well_known().map(|binding| {
        let provider = if flip || wrapper_is_sole_provider(&binding.package) {
            perry_codegen::NativeProvider::Wrapper(binding.lib.clone())
        } else {
            perry_codegen::NativeProvider::Bundled(binding.lib.clone())
        };
        (binding.package.clone(), provider)
    }))
}

/// The program's native modules ([`well_known_iteration_set`]) that the
/// routing decision serves from a wrapper archive.
pub(crate) fn routed_modules(ctx: &CompilationContext) -> BTreeSet<String> {
    ctx.native_routing.routed(&well_known_iteration_set(ctx))
}

/// Refuse a program that imports a native module the routing decision leaves
/// without a provider ([`perry_codegen::NativeRouting::unprovided`]): its
/// wrapper archive is not linked, and the bundled runtime does not implement
/// it, so its calls would compile and then fail at run time. The program's
/// modules are the same [`well_known_iteration_set`] the linker routes.
pub(crate) fn check_native_providers(ctx: &CompilationContext) -> anyhow::Result<()> {
    let errors: Vec<String> = well_known_iteration_set(ctx)
        .iter()
        .filter(|module| ctx.native_routing.unprovided(module))
        .map(|module| {
            let binding = super::well_known::lookup_well_known(module);
            let name = match binding {
                Some(binding) if binding.node_builtin => format!("node:{module}"),
                _ => module.clone(),
            };
            let krate = binding.map_or("its wrapper crate", |binding| binding.krate.as_str());
            format!(
                "{name} has no provider: PERRY_DISABLE_WELL_KNOWN=1 disables its wrapper \
                 crate {krate}, and the bundled runtime doesn't implement it (the whole \
                 module is refused under this setting). Unset PERRY_DISABLE_WELL_KNOWN \
                 to link {krate}."
            )
        })
        .collect();
    if errors.is_empty() {
        Ok(())
    } else {
        Err(anyhow::anyhow!("{}", errors.join("\n")))
    }
}

/// Name wrapper archives needed by emitted object-file symbols but absent from
/// the link line. The caller has already scanned the runtime and stdlib too,
/// so a symbol those archives define does not produce a false missing-wrapper
/// diagnostic. Return one deterministic message per missing archive.
pub(crate) fn missing_ext_archive_diagnostics(
    emitted_undefined: &BTreeSet<String>,
    linked_definitions: &HashSet<&str>,
    resolved_ext_libs: &[PathBuf],
    target: Option<&str>,
) -> Vec<String> {
    let mut missing: BTreeMap<String, (&str, &str)> = BTreeMap::new();
    for symbol in emitted_undefined {
        if linked_definitions.contains(symbol.as_str()) {
            continue;
        }
        let Some(owner) = perry_codegen::ext_registry::well_known_owner_for_symbol(symbol) else {
            continue;
        };
        let Some(binding) = super::well_known::lookup_well_known(owner) else {
            continue;
        };
        let filename = variant_archive_name(&super::well_known::ext_staticlib_filename(
            &binding.archive,
            super::rust_target_triple(target),
        ));
        if resolved_ext_libs
            .iter()
            .any(|path| path.file_name() == Some(OsStr::new(&filename)))
        {
            continue;
        }
        let krate = if binding.in_stdlib_archive() {
            "perry-stdlib-static"
        } else {
            &binding.krate
        };
        missing.entry(filename).or_insert((symbol, krate));
    }
    missing
        .into_iter()
        .map(|(filename, (symbol, krate))| {
            format!(
                "`{symbol}` needs {filename}, but that archive is not linked. \
                 From a Perry source checkout, build it with: cargo build \
                 --release -p {krate}. For an installed Perry, install the \
                 matching extension archive in PERRY_RUNTIME_DIR or PERRY_LIB_DIR."
            )
        })
        .collect()
}
