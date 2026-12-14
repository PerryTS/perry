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
mod native_constants;
mod process_ipc;
mod regex_members;
mod regex_unicode;
mod usage;

#[cfg(test)]
mod construct_only_tests;
#[cfg(test)]
mod pruning_tests;

use super::crypto_ns::module_uses_global_crypto_namespace;
use crate::commands::compile::CompilationContext;

#[path = "feature_detect/computed_members.rs"]
mod computed_members;

fn debug_hir_uses_regex(hir_debug: &str) -> bool {
    hir_debug.contains("RegExp") // RegExp / RegExpDynamic / RegExpEscape / RegExpExec{Index,Groups}
        || hir_debug.contains("StringMatch") // dedicated .match / .matchAll variants
        // Covers both `PathMatchesGlob` and
        // `PathWin32 { method: MatchesGlob, ... }`.
        || hir_debug.contains("MatchesGlob")
        // Dynamic sub-namespace dispatch keeps the method name in a
        // runtime-dispatch expression, but its Debug representation is not
        // guaranteed to be a plain `method: "..."` field. Match the API name
        // itself: a false positive only links the optional engine, whereas a
        // false negative makes `matchesGlob` silently return false.
        || hir_debug.contains("matchesGlob")
        || hir_debug.contains("property: \"glob\"")
        || hir_debug.contains("property: \"globSync\"")
        || hir_debug.contains("method: \"Glob\"")
}

/// zlib per-codec cherry-pick (stdlib cherry-pick): a `node:zlib` import
/// only selects the gzip/deflate base (`compression-gzip`); the Brotli and
/// zstd backends are linked when a matching API token appears anywhere in
/// the lowered HIR. Method calls surface as `method: "brotliCompressSync"`
/// / `NativeMethodCall { … }` tokens, factory calls as
/// `createBrotliCompress` / `createZstdDecompress`, constants as
/// `BROTLI_*` / `ZSTD_*` property reads. A bare substring match
/// over-includes (a user identifier containing "brotli" links the codec —
/// a size, not a correctness, cost); the rule is zero false negatives for
/// statically-lowered call sites. Fully dynamic access (`zlib[name]`) is
/// covered by the deferred-dynamic-code fallback in
/// `build_optimized_libs`, which enables the full `compression` umbrella.
fn debug_hir_uses_zlib_brotli(hir_debug: &str) -> bool {
    hir_debug.contains("rotli") || hir_debug.contains("BROTLI")
}

/// See [`debug_hir_uses_zlib_brotli`] — same contract for the zstd family.
fn debug_hir_uses_zlib_zstd(hir_debug: &str) -> bool {
    hir_debug.contains("zstd") || hir_debug.contains("Zstd") || hir_debug.contains("ZSTD")
}

/// WHATWG compression streams → the `streams-brotli` codec. Unlike
/// [`debug_hir_uses_zlib_brotli`] this CANNOT key on "brotli": the format is
/// a runtime argument (`new CompressionStream(fmt)`), and a format read from a
/// variable leaves no literal in the HIR. So any reference to either
/// constructor enables the codec. Direct construction lowers to
/// `New { class_name: "CompressionStream", .. }`; an alias
/// (`const C = CompressionStream`) to `PropertyGet { property:
/// "CompressionStream", .. }` — the name survives both. Checked separately
/// because "DecompressionStream" does not contain "CompressionStream" (the
/// `c` is lowercase). A fully computed global name is not seen; that case
/// fails loudly at construction in perry-stdlib rather than silently.
fn debug_hir_uses_web_compression_stream(hir_debug: &str) -> bool {
    hir_debug.contains("CompressionStream") || hir_debug.contains("DecompressionStream")
}

fn debug_hir_uses_get_builtin_module(hir_debug: &str) -> bool {
    hir_debug.contains("property: \"getBuiltinModule\"")
        || (hir_debug.contains("module: \"process\"")
            && hir_debug.contains("method: \"getBuiltinModule\""))
}

fn debug_hir_uses_string_normalization(hir_debug: &str) -> bool {
    // `localeCompare` has several static/dynamic HIR spellings. A bare match
    // deliberately over-includes the tables for a same-named user identifier;
    // feature detection permits size-only false positives, not false negatives.
    // Intl.Collator uses the same normalization tables for canonical
    // equivalence and locale-primary weights.
    hir_debug.contains("property: \"normalize\"")
        || hir_debug.contains("localeCompare")
        || hir_debug.contains("property: \"Collator\"")
}

/// `perry-runtime/url-engine` gate. Despite the name it is not only the host
/// parser: `String(url)`, JSON and the setter paths recognize a URL object only
/// under it, so it is needed wherever a URL object can exist.
fn debug_hir_uses_url_engine(hir_debug: &str) -> bool {
    // Dedicated `Url*` HIR variants (static `URL` / `URLSearchParams` /
    // `URLPattern` lowering) and statically lowered `node:url` calls.
    hir_debug.contains("UrlNew")
        || hir_debug.contains("UrlParse")
        || hir_debug.contains("UrlCanParse")
        || hir_debug.contains("UrlPattern")
        || hir_debug.contains("UrlGet")
        || hir_debug.contains("UrlSet")
        || hir_debug.contains("UrlInstance")
        || hir_debug.contains("UrlSearchParams")
        || hir_debug.contains("module: \"url\"")
        // #11121: the URL family used as a VALUE, e.g. `new ns.URL(u)` on a
        // `require("node:url")` namespace, which lowers to a plain
        // `PropertyGet { property: "URL" }` + dynamic construct and carries
        // none of the tokens above. The leading quote keeps `baseUrl` /
        // `imageUrl` identifiers out (same token the `global-url` gate uses).
        || hir_debug.contains("\"URL")
        // A CommonJS `require("node:url")` / `require("url")` resolves the
        // namespace at run time; its members are then reached dynamically.
        || hir_debug.contains("String(\"node:url\")")
        || hir_debug.contains("String(\"url\")")
        // A default or namespace import (`import url from "node:url"`) reaches
        // helpers through that object, so no `module: "url"` marker survives
        // (#12864 follow-up: `url.domainToASCII` alone linked no engine).
        || hir_debug.contains("NativeModuleRef(\"url\")")
        // A TypeScript `require("node:url")` keeps no specifier in the HIR, so
        // the factory name is the only surviving signal (#11560).
        || hir_debug.contains("pathToFileURL")
        // node:module's createRequire accepts file URLs without a named URL
        // constructor; its native installer reaches the URL value operations.
        || hir_debug.contains(r#"module: "module""#)
        || hir_debug.contains(r#"NativeModuleRef("module")"#)
        || hir_debug.contains(r#"String("node:module")"#)
        || hir_debug.contains(r#"String("module")"#)
}

fn imports_fs_promises_glob(hir_module: &perry_hir::Module) -> bool {
    hir_module.imports.iter().any(|import| {
        !import.type_only
            && !import.runtime_erased
            && import
                .source
                .strip_prefix("node:")
                .unwrap_or(&import.source)
                == "fs/promises"
            && import.specifiers.iter().any(|specifier| {
                matches!(
                    specifier,
                    perry_hir::ImportSpecifier::Named { imported, .. } if imported == "glob"
                )
            })
    })
}

/// The Debug text of every piece of lowered code in `hir_module`: module
/// init, top-level functions, AND class bodies (methods, accessors, static
/// blocks, field initializers), which live under `classes`.
fn module_hir_debug(hir_module: &perry_hir::Module) -> String {
    format!(
        "{:?}{:?}{:?}",
        &hir_module.init, &hir_module.functions, &hir_module.classes
    )
}

/// Whether `found` holds for one of the expression roots of `module`'s
/// lowered code: statements of the init, functions and class bodies,
/// parameter defaults, decorators, field initializers and computed keys.
/// `found` descends into an expression itself (closure bodies included,
/// through [`stmts_any_expr`]).
fn module_any_expr(
    module: &perry_hir::Module,
    found: &mut dyn FnMut(&perry_hir::Expr) -> bool,
) -> bool {
    usage::module(module, &mut |expr, _discarded| found(expr))
}

fn stmts_any_expr(
    stmts: &[perry_hir::Stmt],
    found: &mut dyn FnMut(&perry_hir::Expr) -> bool,
) -> bool {
    stmts
        .iter()
        .any(|stmt| perry_hir::walker::stmt_any_expr(stmt, &mut |e| found(e)))
}

/// A BigInt64/BigUint64 view lowers to a numeric `kind` that the HIR debug
/// text never spells by name, yet every element read produces a BigInt.
fn module_uses_bigint_typed_array(module: &perry_hir::Module) -> bool {
    use perry_hir::walker::walk_expr_children;
    use perry_hir::Expr;
    use perry_hir::{TYPED_ARRAY_KIND_BIGINT64, TYPED_ARRAY_KIND_BIGUINT64};

    fn uses(expr: &Expr) -> bool {
        match expr {
            Expr::TypedArrayNew { kind, .. } | Expr::NativeArenaView { kind, .. }
                if matches!(
                    *kind,
                    TYPED_ARRAY_KIND_BIGINT64 | TYPED_ARRAY_KIND_BIGUINT64
                ) =>
            {
                return true
            }
            Expr::Closure { body, .. } if stmts_any_expr(body, &mut uses) => return true,
            _ => {}
        }
        let mut found = false;
        walk_expr_children(expr, &mut |child| found = found || uses(child));
        found
    }

    module_any_expr(module, &mut uses)
}

/// `global-math`: does the program evaluate the `Math` namespace object?
///
/// Direct calls (`Math.max(a, b)`) lower to intrinsics and never read it. A
/// value read keeps the namespace receiver (`PropertyGet { PropertyGet {
/// GlobalGet(0), "Math" }, "cos" }`), as do `Math` itself, `globalThis.Math`
/// and `globalThis["Math"]`: every one names `Math` as a property. A member
/// read off the bare `GlobalGet(0)` receiver is counted too, except as a
/// call's callee: that shape is the collapsed intrinsic surface
/// (`console.log(…)`, a declined `Math.f()`), dispatched by name and never
/// through the namespace object. A `"Math"` string that is no property key
/// is not a use.
fn module_uses_global_math(module: &perry_hir::Module) -> bool {
    use perry_hir::walker::walk_expr_children;
    use perry_hir::Expr;

    fn is_math_member(name: &str) -> bool {
        matches!(
            name,
            "abs"
                | "acos"
                | "acosh"
                | "asin"
                | "asinh"
                | "atan"
                | "atan2"
                | "atanh"
                | "cbrt"
                | "ceil"
                | "clz32"
                | "cos"
                | "cosh"
                | "exp"
                | "expm1"
                | "f16round"
                | "floor"
                | "fround"
                | "hypot"
                | "imul"
                | "log"
                | "log1p"
                | "log2"
                | "log10"
                | "max"
                | "min"
                | "pow"
                | "random"
                | "round"
                | "sign"
                | "sin"
                | "sinh"
                | "sqrt"
                | "tan"
                | "tanh"
                | "trunc"
        )
    }

    fn uses(expr: &Expr) -> bool {
        match expr {
            Expr::PropertyGet { property, .. } if property == "Math" => return true,
            Expr::PropertyGet {
                object, property, ..
            } if matches!(object.as_ref(), Expr::GlobalGet(0)) && is_math_member(property) => {
                return true
            }
            Expr::IndexGet { index, .. } | Expr::RegionOut { index, .. } if matches!(index.as_ref(), Expr::String(s) if s == "Math") => {
                return true
            }
            Expr::Closure { body, .. } if stmts_any_expr(body, &mut uses) => return true,
            _ => {}
        }
        let collapsed_callee = match expr {
            Expr::Call { callee, .. }
            | Expr::RegionCall { callee, .. }
            | Expr::CallSpread { callee, .. } => {
                matches!(callee.as_ref(), Expr::PropertyGet { object, .. }
                    if matches!(object.as_ref(), Expr::GlobalGet(0)))
                .then_some(callee.as_ref() as *const Expr)
            }
            _ => None,
        };
        let mut found = false;
        walk_expr_children(expr, &mut |child| {
            if !found && collapsed_callee != Some(child as *const Expr) {
                found = uses(child);
            }
        });
        found
    }

    module_any_expr(module, &mut uses)
}

/// A materialized process object can escape through aliases, arguments or
/// computed member access. Select its optional hooks at that source, rather
/// than treating every unrelated `on`/`emit` property as a process operation.
/// Dedicated process intrinsics and explicit imports are handled separately.
fn module_uses_process_object(module: &perry_hir::Module) -> bool {
    use perry_hir::walker::walk_expr_children;
    use perry_hir::Expr;

    fn uses(expr: &Expr) -> bool {
        match expr {
            // `process.dlopen` loads an authenticated addon; the call itself
            // touches no process state. What the addon reaches is its own
            // fact: an open one installs every subsystem (`addon_world`).
            Expr::NativeMethodCall {
                module,
                method,
                object: None,
                ..
            } if module == "process" && method == "dlopen" => {}
            Expr::NativeModuleRef(module) | Expr::NativeMethodCall { module, .. }
                if matches!(
                    module.as_str(),
                    "process" | "process.default" | "process.namespace"
                ) =>
            {
                return true;
            }
            // This also covers globalThis.process and a computed literal key.
            // Unknown global keys are covered by global_object::may_escape.
            Expr::PropertyGet { property, .. } if property == "process" => return true,
            Expr::IndexGet { index, .. } | Expr::RegionOut { index, .. } if matches!(index.as_ref(), Expr::String(key) if key == "process") =>
            {
                return true;
            }
            Expr::Closure { body, .. } if stmts_any_expr(body, &mut uses) => return true,
            _ => {}
        }
        let mut found = false;
        walk_expr_children(expr, &mut |child| found |= uses(child));
        found
    }

    module_any_expr(module, &mut uses)
}

/// `process` itself: the module, its namespace or default, or the global's
/// `process` read by a literal key.
fn process_ref(expr: &perry_hir::Expr) -> bool {
    match expr {
        perry_hir::Expr::NativeModuleRef(module) => matches!(
            module.as_str(),
            "process" | "process.default" | "process.namespace"
        ),
        perry_hir::Expr::PropertyGet {
            object, property, ..
        } => {
            property == "process"
                && matches!(
                    object.as_ref(),
                    perry_hir::Expr::GlobalGet(0) | perry_hir::Expr::GlobalThisExpr
                )
        }
        perry_hir::Expr::IndexGet { object, index, .. }
        | perry_hir::Expr::RegionOut { object, index, .. } => {
            matches!(index.as_ref(), perry_hir::Expr::String(key) if key == "process")
                && matches!(
                    object.as_ref(),
                    perry_hir::Expr::GlobalGet(0) | perry_hir::Expr::GlobalThisExpr
                )
        }
        _ => false,
    }
}

/// Whether the module can read a member of `process` under a run-time key:
/// `process[k]` with a key that is not a literal (or the literal
/// `getBuiltinModule`), or `process` used as a value (stored, passed,
/// returned), after which any code may index it. A literal member read
/// (`process.env`, `process.stdout.write(..)`) and a call of a process
/// method name their member. `process.getBuiltinModule` by name is
/// `uses_get_builtin_module`.
fn module_reads_process_by_value(module: &perry_hir::Module) -> bool {
    use perry_hir::walker::walk_expr_children;
    use perry_hir::Expr;

    fn reads(expr: &Expr) -> bool {
        match expr {
            Expr::PropertyGet { object, .. } if process_ref(object) => return false,
            Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. }
                if process_ref(object) =>
            {
                return !matches!(index.as_ref(), Expr::String(key) if key != "getBuiltinModule")
                    || reads(index);
            }
            Expr::NativeMethodCall {
                module,
                object,
                args,
                ..
            } if matches!(
                module.as_str(),
                "process" | "process.default" | "process.namespace"
            ) && object.as_deref().is_none_or(process_ref) =>
            {
                return args.iter().any(reads);
            }
            expr if process_ref(expr) => return true,
            Expr::Closure { body, .. } => return stmts_any_expr(body, &mut reads),
            _ => {}
        }
        let mut found = false;
        walk_expr_children(expr, &mut |child| found |= reads(child));
        found
    }

    module_any_expr(module, &mut reads)
}

/// The `performance.now()` sites of the module
/// (`perry_hir::folded_call::global_performance_now`), counted once per
/// source position. Each spells `"performance"` once in the HIR debug text,
/// so a text count above this number is another use of `performance`. A site
/// the walk misses, or two sites at one position, only make that count larger.
fn performance_now_calls(module: &perry_hir::Module) -> usize {
    use perry_hir::walker::walk_expr_children;
    use perry_hir::Expr;

    fn visit(expr: &Expr, sites: &mut std::collections::BTreeSet<u32>) {
        if let Expr::Call { callee, args, .. } = expr {
            if perry_hir::folded_call::global_performance_now(callee, args) {
                if let Expr::PropertyGet { object, .. } = callee.as_ref() {
                    if let Expr::PropertyGet { byte_offset, .. } = object.as_ref() {
                        sites.insert(*byte_offset);
                    }
                }
                return;
            }
        }
        if let Expr::Closure { body, .. } = expr {
            stmts_any_expr(body, &mut |e| {
                visit(e, sites);
                false
            });
        }
        walk_expr_children(expr, &mut |child| visit(child, sites));
    }

    let mut sites = std::collections::BTreeSet::new();
    module_any_expr(module, &mut |e| {
        visit(e, &mut sites);
        false
    });
    sites.len()
}

/// The module names `process.report`: a member read of `process` by the
/// literal key `report`, or `report` imported or re-exported from
/// `node:process`. A local or parameter that happens to be named `report` is
/// not a use. `process` used as a value is `module_reads_process_by_value`.
fn module_names_process_report(module: &perry_hir::Module) -> bool {
    use perry_hir::walker::walk_expr_children;
    use perry_hir::Expr;

    fn names(expr: &Expr) -> bool {
        match expr {
            Expr::PropertyGet {
                object, property, ..
            } if property == "report" && process_ref(object) => return true,
            Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. }
                if process_ref(object)
                    && matches!(index.as_ref(), Expr::String(key) if key == "report") =>
            {
                return true;
            }
            Expr::Closure { body, .. } if stmts_any_expr(body, &mut names) => return true,
            _ => {}
        }
        let mut found = false;
        walk_expr_children(expr, &mut |child| found = found || names(child));
        found
    }

    let is_process =
        |source: &str| matches!(source.strip_prefix("node:").unwrap_or(source), "process");
    module.imports.iter().any(|import| {
        !import.type_only
            && is_process(&import.source)
            && import.specifiers.iter().any(|specifier| {
                matches!(specifier, perry_hir::ImportSpecifier::Named { imported, .. } if imported == "report")
            })
    }) || module.exports.iter().any(|export| match export {
        perry_hir::Export::ReExport { source, imported, .. } => {
            is_process(source) && imported == "report"
        }
        perry_hir::Export::ExportAll { source }
        | perry_hir::Export::NamespaceReExport { source, .. } => is_process(source),
        _ => false,
    }) || module_any_expr(module, &mut names)
}

fn module_uses_webassembly_namespace(module: &perry_hir::Module) -> bool {
    use perry_hir::walker::walk_expr_children;
    use perry_hir::Expr;

    fn is_global_object_value(expr: &Expr) -> bool {
        matches!(expr, Expr::GlobalThisExpr)
            || matches!(expr, Expr::PropertyGet { object, property, .. }
                if matches!(object.as_ref(), Expr::GlobalGet(0)) && property == "globalThis")
    }

    fn is_global_receiver(expr: &Expr) -> bool {
        matches!(expr, Expr::GlobalGet(0)) || is_global_object_value(expr)
    }

    fn expr_uses_namespace(expr: &Expr) -> bool {
        // A materialized global object can escape through aliases or calls.
        // The caller's WebAssembly token guard bounds this conservative fallback.
        if is_global_object_value(expr) {
            return true;
        }
        if let Expr::PropertyGet {
            object, property, ..
        } = expr
        {
            if property == "WebAssembly" && is_global_receiver(object) {
                return true;
            }
        }
        // Computed keys can still be locals here, before constant propagation.
        // The caller retains the WebAssembly token guard for these reads.
        if let Expr::IndexGet { object, .. } | Expr::RegionOut { object, .. } = expr {
            if is_global_receiver(object) {
                return true;
            }
        }
        // Expression descent visits closure defaults, but not closure bodies.
        if let Expr::Closure { body, .. } = expr {
            if stmts_any_expr(body, &mut expr_uses_namespace) {
                return true;
            }
        }
        let mut found = false;
        walk_expr_children(expr, &mut |child| {
            found = found || expr_uses_namespace(child);
        });
        found
    }

    module_any_expr(module, &mut expr_uses_namespace)
}

fn module_uses_json_format(module: &perry_hir::Module) -> bool {
    use perry_hir::walker::{stmt_any_expr, walk_expr_children};
    use perry_hir::{Expr, Function, Stmt};

    fn formatter_offset(name: &str) -> Option<usize> {
        match name {
            "formatWithOptions" | "assert" | "timeLog" => Some(1),
            "log" | "info" | "warn" | "error" | "debug" | "trace" | "dirxml" | "group"
            | "groupCollapsed" | "format" => Some(0),
            _ => None,
        }
    }
    fn format_args_need_json(args: &[Expr], offset: usize) -> bool {
        if args.len() <= offset + 1 {
            return false;
        }
        match &args[offset] {
            Expr::String(fmt) => {
                let bytes = fmt.as_bytes();
                let mut i = 0;
                while i + 1 < bytes.len() {
                    if bytes[i] == b'%' {
                        if bytes[i + 1] == b'j' {
                            return true;
                        }
                        i += 2;
                    } else {
                        i += 1;
                    }
                }
                false
            }
            Expr::New { .. }
            | Expr::NewDynamic { .. }
            | Expr::NewDynamicSpread { .. }
            | Expr::Object(_)
            | Expr::Array(..)
            | Expr::ArraySpread(_) => false,
            Expr::Number(_)
            | Expr::Integer(_)
            | Expr::BigInt(_)
            | Expr::Bool(_)
            | Expr::Null
            | Expr::Undefined => false,
            // Runtime strings may contain %j, including through parameters.
            _ => true,
        }
    }
    fn namespace_value(expr: &Expr) -> bool {
        matches!(expr, Expr::NativeModuleRef(name)
            if matches!(name.trim_start_matches("node:"), "util" | "console"))
            || matches!(expr, Expr::PropertyGet { property, .. } if property == "console")
    }
    fn expr_uses_json_format(expr: &Expr) -> bool {
        if let Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. } = expr {
            if let Expr::PropertyGet {
                object, property, ..
            } = callee.as_ref()
            {
                if let Some(offset) = formatter_offset(property) {
                    // The callee is consumed here, rather than escaping as a
                    // function value. A single argument cannot substitute %j.
                    return format_args_need_json(args, offset)
                        || (!namespace_value(object) && expr_uses_json_format(object))
                        || args.iter().any(expr_uses_json_format);
                }
            }
        }
        if let Expr::NativeMethodCall {
            module,
            method,
            args,
            object,
            ..
        } = expr
        {
            if matches!(module.trim_start_matches("node:"), "util" | "console") {
                if let Some(offset) = formatter_offset(method) {
                    return format_args_need_json(args, offset)
                        || object.as_deref().is_some_and(expr_uses_json_format)
                        || args.iter().any(expr_uses_json_format);
                }
            }
        }
        // Extracted formatters and namespaces may be called with runtime
        // strings later. A computed global lookup can obtain console too.
        if namespace_value(expr)
            || matches!(expr, Expr::PropertyGet { property, .. }
                if formatter_offset(property).is_some())
            || matches!(expr, Expr::IndexGet { object, .. } | Expr::RegionOut { object, .. }
                if matches!(object.as_ref(), Expr::GlobalGet(0) | Expr::GlobalThisExpr))
        {
            return true;
        }
        if let Expr::Closure { body, .. } = expr {
            if stmts_use_json_format(body) {
                return true;
            }
        }
        let mut found = false;
        walk_expr_children(expr, &mut |child| {
            found = found || expr_uses_json_format(child);
        });
        found
    }
    fn stmts_use_json_format(stmts: &[Stmt]) -> bool {
        stmts
            .iter()
            .any(|stmt| stmt_any_expr(stmt, &mut expr_uses_json_format))
    }

    fn decorators_use_json_format(decorators: &[perry_hir::Decorator]) -> bool {
        decorators
            .iter()
            .any(|decorator| decorator.args.iter().any(expr_uses_json_format))
    }

    fn function_uses_json_format(function: &Function) -> bool {
        function.params.iter().any(|param| {
            param.default.as_ref().is_some_and(expr_uses_json_format)
                || decorators_use_json_format(&param.decorators)
        }) || stmts_use_json_format(&function.body)
            || decorators_use_json_format(&function.decorators)
    }

    stmts_use_json_format(&module.init)
        || module.functions.iter().any(function_uses_json_format)
        || module.classes.iter().any(|class| {
            class
                .extends_expr
                .as_deref()
                .is_some_and(expr_uses_json_format)
                || class
                    .constructor
                    .iter()
                    .chain(&class.methods)
                    .chain(&class.static_methods)
                    .chain(class.getters.iter().map(|(_, function)| function))
                    .chain(class.setters.iter().map(|(_, function)| function))
                    .any(function_uses_json_format)
                || class
                    .fields
                    .iter()
                    .chain(&class.static_fields)
                    .any(|field| {
                        field.init.as_ref().is_some_and(expr_uses_json_format)
                            || field.key_expr.as_ref().is_some_and(expr_uses_json_format)
                            || decorators_use_json_format(&field.decorators)
                    })
                || class.computed_members.iter().any(|member| {
                    expr_uses_json_format(&member.key_expr)
                        || function_uses_json_format(&member.function)
                })
                || decorators_use_json_format(&class.decorators)
        })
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
pub(crate) fn detect_program_optional_feature_usage(ctx: &mut CompilationContext) {
    let modules = std::mem::take(&mut ctx.native_modules);
    for module in modules.values() {
        let view = intrinsic_view(module);
        let module = view.as_ref().unwrap_or(module);
        let computed = computed_members::scan(module, &modules);
        detect_optional_feature_usage_with_capabilities(ctx, module, computed);
    }
    ctx.native_modules = modules;
}

/// `module` with every namespace pair replaced by its intrinsic arm, or None
/// when it holds no pair.
fn intrinsic_view(module: &perry_hir::Module) -> Option<perry_hir::Module> {
    fn pair(expr: &perry_hir::Expr) -> bool {
        match expr {
            perry_hir::Expr::NamespacePatched(_) => return true,
            perry_hir::Expr::Closure { body, .. } if stmts_any_expr(body, &mut pair) => {
                return true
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
) {
    if paths.is_empty() {
        return;
    }
    let modules = std::mem::take(&mut ctx.native_modules);
    for path in paths {
        if let Some(module) = modules.get(path) {
            let computed = computed_members::scan(module, &modules);
            detect_optional_feature_usage_with_capabilities(ctx, module, computed);
        }
    }
    ctx.native_modules = modules;
}

/// Inspect one lowered module using the producers already collected in ctx.
#[cfg(test)]
pub(super) fn detect_optional_feature_usage(
    ctx: &mut CompilationContext,
    hir_module: &perry_hir::Module,
) {
    let computed = computed_members::scan(hir_module, &ctx.native_modules);
    detect_optional_feature_usage_with_capabilities(ctx, hir_module, computed);
}

fn detect_optional_feature_usage_with_capabilities(
    ctx: &mut CompilationContext,
    hir_module: &perry_hir::Module,
    computed: computed_members::Capabilities,
) {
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
    // A native-browser program runs in the host's realm: every bare global
    // (fetch, Headers, Request, Response, Blob, File, FormData,
    // BroadcastChannel, crypto, the Web Streams constructors) is the window's
    // own member, which native-host lowering reads and constructs through the
    // realm (`native_host::global_reference`), and the embedder links
    // perry-runtime only. A global's name selects no perry-stdlib feature
    // there; Perry's implementations exist only in Perry's realm. A
    // perry-stdlib symbol codegen would still emit is named by the provider
    // check (`perry_codegen::providers`), which rejects the compile.
    let globals_are_perrys = ctx.native_browser_code_type.is_none();
    let unicode_producer = regex_unicode::needed(hir_module);
    log::debug!(
        "regex Unicode selection in {}: producer={unicode_producer}, opaque_members={}",
        hir_module.name,
        computed.opaque_members
    );
    ctx.uses_regex_unicode |= unicode_producer;
    // A route that may hand a pattern to the compiler needs the engine too:
    // `String.prototype.match` read through a run-time key, `.call` on it or
    // `super.match` leaves no regex token for the gate below (#16108).
    ctx.uses_regex |= unicode_producer;
    ctx.reaches_node_module_by_value |= global_object::may_escape(hir_module)
        || native_constants::module_loader_reached(hir_module)
        || module_reads_process_by_value(hir_module);
    // The global `crypto` object resolves its members by name through
    // perry-stdlib's crypto install (`link_stage/runtime_installs.rs`).
    ctx.crypto_names_open |= crypto_names::module_reads_global_crypto(hir_module)
        || global_object::may_escape(hir_module);
    // A global object used as a value reaches `Temporal`, `process.report` and
    // the rest by a run-time key. That reach is recorded apart from the
    // `uses_*` flags, which stay static uses, so that
    // `perry.dynamicCode.exclude` can leave it out.
    ctx.global_object_escapes |= global_object::may_escape(hir_module);
    ctx.has_opaque_imports |= global_object::has_opaque_imports(hir_module);
    ctx.uses_promises |= [
        "Promise",
        "is_async: true",
        "was_plain_async: true",
        "Await(",
        "fromAsync",
        "DynamicImport",
        "AsyncDisposableStack",
        "disposeAsync",
    ]
    .iter()
    .any(|name| hir_debug.contains(name));
    ctx.uses_iterators |= [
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
    ctx.uses_string_methods |= "at charAt charCodeAt codePointAt slice match matchAll search \
        concat indexOf includes lastIndexOf startsWith endsWith toUpperCase toLowerCase trim \
        trimStart trimLeft trimEnd trimRight substring substr toLocaleLowerCase \
        toLocaleUpperCase repeat split replace replaceAll padStart padEnd normalize \
        localeCompare isWellFormed toWellFormed big blink bold fixed italics small strike sub \
        sup anchor link fontcolor fontsize prototype __proto__"
        .split_whitespace()
        .any(|name| hir_debug.contains(&format!("\"{name}\"")))
        || ["ReflectGet", "ObjectGetPrototypeOf", "getOwnPropertyDescriptor"]
            .iter()
            .any(|name| hir_debug.contains(name));
    ctx.uses_collections |= [
        "MapNew",
        "SetNew",
        "WeakMap",
        "WeakSet",
        "MapGroupBy",
        "\"Map\"",
        "\"Set\"",
    ]
    .iter()
    .any(|name| hir_debug.contains(name));
    ctx.uses_typedarray |= global_object::may_escape(hir_module)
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
            "ProcessStdin",
            // The embedded-file read of `perry` returns a Buffer.
            "readEmbedded",
        ]
        .iter()
        .any(|name| hir_debug.contains(name))
        || hir_module.imports.iter().any(|import| {
            !import.type_only
                && matches!(
                    import
                        .source
                        .strip_prefix("node:")
                        .unwrap_or(&import.source),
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
                        // Modules whose results are Buffers without the program
                        // naming one: compressed output, byte-mode stream chunks,
                        // StringDecoder lastChar, WebSocket messages, BLOB columns.
                        | "zlib"
                        | "stream"
                        | "stream/consumers"
                        | "string_decoder"
                        | "ws"
                        | "better-sqlite3"
                        | "bun:sqlite"
                        // Well-known providers whose code is not in this repo.
                        | "pg"
                        | "mysql2"
                        | "mysql2/promise"
                        | "tursodb"
                        | "iroh"
                        // tty.ReadStream reads hand out Buffers.
                        | "tty"
                )
        });
    ctx.uses_event_target |= global_object::may_escape(hir_module)
        || [
            "Event",
            "CustomEvent",
            "EventTarget",
            "DOMException",
            "AbortSignal",
            "AbortController",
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
    ctx.uses_navigator |= global_object::may_escape(hir_module)
        || ["navigator", "Navigator"]
            .iter()
            .any(|name| hir_debug.contains(&format!("\"{name}\"")));
    ctx.uses_messaging |= global_object::may_escape(hir_module)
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
    ctx.needs_stdlib |= globals_are_perrys && hir_debug.contains(r#""BroadcastChannel""#);
    ctx.uses_os |= global_object::may_escape(hir_module)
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
    ctx.uses_performance_now |= performance_now_sites > 0;
    ctx.uses_perf_hooks |= global_object::may_escape(hir_module)
        || performance_beyond_now
        || hir_debug.contains(r#""perf_hooks""#);
    // The legacy locale-string node also represents ordinary numbers.
    let date_debug = hir_debug.replace("DateToLocaleString(", "ToLocaleString(");
    let date_named = hir_debug.contains(r#""Date""#)
        || date_debug
            .as_bytes()
            .windows(5)
            .any(|w| &w[..4] == b"Date" && w[4].is_ascii_uppercase());
    ctx.uses_date_named |= date_named;
    ctx.uses_date |= global_object::may_escape(hir_module) || date_named;
    ctx.uses_turnloop |= hir_debug.contains(r#""perry/thread""#);
    ctx.uses_thread_codec |= global_object::may_escape(hir_module)
        || performance_beyond_now
        || [
            "AtomicsWaitAsync",
            "StructuredClone",
            "structuredClone",
            "perry/thread",
            "MessageChannel",
            "MessagePort",
            "BroadcastChannel",
        ]
        .iter()
        .any(|name| hir_debug.contains(name));
    ctx.uses_json_format |= module_uses_json_format(hir_module);
    ctx.uses_dynamic_native_constants |= native_constants::may_escape(hir_module);
    // A global object used as a value reaches every global by a runtime key
    // (`globalThis[k]`), so every namespace and web member table the realm
    // holds must be complete: the same reach as a dynamic-code site. Without
    // its feature a namespace is born tag-only (`Math` with no members).
    if global_object::may_escape(hir_module) {
        ctx.uses_global_math = true;
        ctx.uses_global_json = true;
        ctx.uses_global_reflect = true;
        ctx.uses_global_atomics = true;
        ctx.uses_global_url = true;
        ctx.uses_global_text = true;
        ctx.uses_global_websocket = true;
        ctx.uses_global_webcrypto = true;
        ctx.uses_global_webfetch = true;
    }
    if hir_debug.contains("Proxy")
        || hir_debug.contains("GlobalThisExpr")
        || hir_debug.contains("property: \"globalThis\"")
    {
        ctx.uses_proxy = true;
    }
    // Literals, constructors, BigInt views and value-form builtin references.
    // An escaped global object can obtain the constructor through a runtime key.
    if hir_debug.contains("BigInt")
        || hir_debug.contains("Bigint")
        || hir_debug.contains("bigint")
        || hir_debug.contains("Buffer")
        || hir_debug.contains("BigUint64")
        || hir_debug.contains("GlobalThisExpr")
        || module_uses_bigint_typed_array(hir_module)
        || hir_debug.contains("property: \"globalThis\"")
    {
        ctx.uses_bigint = true;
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
        ctx.uses_bigint = true;
    }
    // `process[key]` can name `report`: a read of `process` under a run-time
    // key, or `process` used as a value, which any code may then index. An
    // opaque key on another object cannot reach it.
    if module_reads_process_by_value(hir_module) {
        ctx.reached_by_run_time_key
            .insert(super::super::dynamic_code::DynamicGroup::Diagnostics);
    }
    ctx.uses_date_computed_member_keys |= computed.date_members;
    // `Date[key]` can name `toTemporalInstant`. A `Date` reached only through
    // an escaped global object is the global escape's reach instead.
    if ctx.uses_date_named && ctx.uses_date_computed_member_keys {
        ctx.reached_by_run_time_key
            .insert(super::super::dynamic_code::DynamicGroup::Temporal);
    }
    ctx.uses_computed_member_keys |= computed.opaque_members;
    ctx.uses_file_handle_capability |= computed.file_handles;
    ctx.uses_bun_file_capability |= computed.bun_files;
    if computed.json_members || (ctx.uses_bun_file_capability && ctx.uses_computed_member_keys) {
        ctx.uses_json_engine = true;
    }

    // Web Streams constructors and FileHandle.readableWebStream call the
    // stdlib factories. Select them when an API is named, including extracted
    // methods and uses in class/function bodies, rather than for every
    // fs/promises import. The FileHandle reaches the factory through its slot.
    if globals_are_perrys
        && ([
            "CompressionStream",
            "DecompressionStream",
            "TextEncoderStream",
            "TextDecoderStream",
            "readableWebStream",
        ]
        .iter()
        .any(|name| hir_debug.contains(name))
            || (ctx.uses_file_handle_capability && ctx.uses_computed_member_keys))
    {
        ctx.needs_stdlib = true;
        ctx.native_module_imports.insert("stream/web".to_string());
    }

    // Detect fetch() usage — js_fetch_with_options lives in perry-stdlib
    if hir_module.uses_fetch && globals_are_perrys {
        ctx.needs_stdlib = true;
        ctx.uses_fetch = true;
    }

    // Robust fallback for fetch detection. The ~30 `ctx.uses_fetch` set-sites in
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
    if !ctx.uses_fetch && globals_are_perrys {
        if hir_debug.contains("class_name: \"Headers\"")
            || hir_debug.contains("class_name: \"Request\"")
            || hir_debug.contains("class_name: \"Response\"")
            || hir_debug.contains("class_name: \"FormData\"")
            || hir_debug.contains("class_name: \"Blob\"")
            || hir_debug.contains("class_name: \"File\"")
            || hir_debug.contains("FetchWithOptions")
            || hir_debug.contains("FetchGetWithAuth")
            || hir_debug.contains("FetchPostWithAuth")
        {
            ctx.needs_stdlib = true;
            ctx.uses_fetch = true;
        }
    }
    if std::env::var_os("PERRY_FETCH_DIAG").is_some() {
        eprintln!(
            "[perry-fetch-diag] module hir.uses_fetch={} -> ctx.uses_fetch={}",
            hir_module.uses_fetch, ctx.uses_fetch
        );
    }

    // Issue #76 — auto-link the wasmi host runtime when any module
    // references `WebAssembly.*`. Without this the user has to remember
    // `--enable-wasm-runtime`; with it the flag is only needed when they
    // want to override the auto-detection (e.g. force-link for plugins
    // they'll dlopen later).
    if hir_module.uses_webassembly {
        ctx.needs_wasm_runtime = true;
    }

    // Namespace values and aliases need the host too, but an unrelated field
    // such as vm.measureMemory().WebAssembly must not require that archive.
    if !ctx.needs_wasm_runtime
        && hir_debug.contains("\"WebAssembly\"")
        && module_uses_webassembly_namespace(hir_module)
    {
        ctx.needs_wasm_runtime = true;
    }

    // Detect crypto.* builtin usage (randomBytes/randomUUID/sha256/md5 used
    // without `import crypto`). The runtime symbols live behind the
    // perry-stdlib `crypto` Cargo feature, so we need to flip that on for
    // auto-optimize. Text-grep the serialized Debug form for the established
    // dedicated HIR variants. The global WebCrypto namespace path below uses
    // a structured walk because it is an ordinary `PropertyGet`.
    {
        let uses_global_crypto_namespace = module_uses_global_crypto_namespace(hir_module);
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
            ctx.needs_stdlib = true;
            ctx.uses_crypto_builtins = true;
        }
    }

    // zlib per-codec cherry-pick: flag Brotli / zstd API usage so
    // `build_optimized_libs` can add `compression-brotli` /
    // `compression-zstd` on top of the `compression-gzip` base that a
    // `node:zlib` import selects. Scan classes too — a codec call inside a
    // static method body must not be stripped from an auto-optimized build.
    {
        if debug_hir_uses_zlib_brotli(&hir_debug) {
            ctx.uses_zlib_brotli = true;
        }
        if debug_hir_uses_zlib_zstd(&hir_debug) {
            ctx.uses_zlib_zstd = true;
        }
        if debug_hir_uses_web_compression_stream(&hir_debug) {
            ctx.uses_web_compression_stream = true;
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
            ctx.uses_regex = true;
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
            ctx.uses_temporal = true;
        }
        // `Reflect.get(globalThis, "Temporal")` names the global by a literal
        // through an escaped global object: a static use, not run-time reach.
        // (`Intl` and the URL family already match their quoted names above.)
        if global_object::may_escape(hir_module) && hir_debug.contains("String(\"Temporal\")") {
            ctx.uses_temporal = true;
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
            ctx.uses_event_emitter = true;
            // Treat native EventEmitter use exactly like a `node:events` import
            // so the `bundled-events` module helpers are linked. Idempotent —
            // a set.
            ctx.native_module_imports.insert("events".to_string());
        }
    }

    {
        // Bare `Bun.*` calls have no import declaration. Lowering gives them
        // the same `module: "bun"` marker as imported calls; retain it so the
        // optimized runtime includes #9600's utility backends.
        if hir_debug.contains("module: \"bun\"") || hir_debug.contains("NativeModuleRef(\"bun\")") {
            ctx.native_module_imports.insert("bun".to_string());
        }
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
        ctx.uses_turnloop = true;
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
        ctx.uses_turnloop = true;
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
        ctx.uses_url = true;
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
            ctx.uses_string_normalize = true;
        }
        if hir_debug.contains("\"Segmenter\"") {
            ctx.uses_intl_segmenter = true;
        }
        if hir_debug.contains("\"DisplayNames\"") || hir_debug.contains("Intl.DisplayNames") {
            ctx.uses_intl_display_names = true;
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
            ctx.uses_intl_namespace = true;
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
            ctx.uses_global_math = true;
        }
        // Direct serialization needs its cache roots, but cannot create a
        // parsed value or lazy tape. Namespace values still select the engine.
        ctx.uses_json_format |=
            hir_debug.contains("JsonStringify") || hir_debug.contains("JsonIsRawJson");
        if hir_debug.contains("JsonParse")
            || hir_debug.contains("requireJsonDisk")
            || hir_debug.contains("JsonRawJson")
            || hir_debug.contains("property: \"json\"")
            || hir_debug.contains("method: \"json\"")
        {
            ctx.uses_json_engine = true;
        }
        if hir_debug.contains("\"JSON\"")
            || ["parse", "stringify", "rawJSON", "isRawJSON"]
                .iter()
                .any(|name| {
                    hir_debug.contains(&format!("object: GlobalGet(0), property: \"{name}\""))
                })
        {
            ctx.uses_global_json = true;
        }
        if hir_debug.contains("\"Reflect\"") {
            ctx.uses_global_reflect = true;
        }
        if hir_debug.contains("\"Atomics\"") {
            ctx.uses_global_atomics = true;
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
            ctx.uses_global_url = true;
        }
        // Both spellings, and the second one is load-bearing since #340/#341:
        // a quoted type name (`(globalThis as any).TextDecoder`, `"TextDecoder"`)
        // AND the HIR nodes the text lowering folds a construction into
        // (`TextEncoderNew`, `TextDecoderNew`, `TextDecoderDecode`, …), which
        // carry no quotes at all. A text instance is now an ordinary object
        // linked to `TextEncoder.prototype` / `TextDecoder.prototype`, and those
        // prototypes — carrying the family's methods and accessors — are built
        // by `populate_builtin_prototype_methods` only under this feature. So a
        // program that constructs a decoder without ever naming the type in
        // quotes used to get an instance with no prototype, and every
        // `d.decode` / `d.encoding` read on it answered `undefined`. Measured;
        // `crates/perry/tests/text_decoder_dynamic_surface.rs` is exactly that
        // program shape.
        if hir_debug.contains("\"Text")
            || hir_debug.contains("TextEncoder")
            || hir_debug.contains("TextDecoder")
        {
            ctx.uses_global_text = true;
        }
        if hir_debug.contains("\"WebSocket\"") {
            ctx.uses_global_websocket = true;
        }
        if hir_debug.contains("rypto") || hir_debug.contains("\"subtle\"") {
            ctx.uses_global_webcrypto = true;
        }
        // A native-browser program reads these globals from the host realm
        // (`globals_are_perrys` above): Perry installs no global fetch surface
        // there, so a `new Blob()` or `x instanceof File` selects nothing.
        if globals_are_perrys
            && (ctx.uses_fetch
                || hir_debug.contains("\"Headers\"")
                || hir_debug.contains("\"Request\"")
                || hir_debug.contains("\"Response\"")
                || hir_debug.contains("\"Blob\"")
                || hir_debug.contains("\"File\"")
                || hir_debug.contains("\"FormData\"")
                || hir_debug.contains("\"fetch\""))
        {
            ctx.uses_global_webfetch = true;
            // Installing the global surface also installs what the runtime
            // calls through it: the constructors register from perry-stdlib
            // web-fetch (install_fetch), so the stdlib must be linked.
            ctx.needs_stdlib = true;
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
            ctx.uses_proc_ipc = true;
        }
        // A discarded, statically isolated signal/exit arrow registration
        // cannot expose an IPC channel. Unknown callbacks/events and escaping
        // listener results still select the full process namespace (#13659).
        if process_ipc::needed(hir_module) {
            ctx.uses_proc_ipc = true;
        }
        // `Intl.Locale`, `Intl.getCanonicalLocales(...)`, and
        // `Intl.*.supportedLocalesOf(...)` gate `perry-runtime/intl-locale`
        // (ICU4X BCP-47 canonicalization + likely-subtag expansion). These lower
        // with the constructor/method name as a `property` token.
        if hir_debug.contains("property: \"getCanonicalLocales\"")
            || hir_debug.contains("property: \"supportedLocalesOf\"")
            || hir_debug.contains("property: \"Locale\"")
        {
            ctx.uses_intl_locale = true;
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
            ctx.uses_intl_datetime = true;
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
            ctx.uses_diagnostics = true;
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
            ctx.uses_dgram = true;
        }
        // child_process the same way: its stdio pipes are net sockets.
        let imports_child_process_or_create_require = hir_module.imports.iter().any(|import| {
            if import.type_only || import.runtime_erased {
                return false;
            }
            let bare = import
                .source
                .strip_prefix("node:")
                .unwrap_or(&import.source);
            bare == "child_process"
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
        {
            ctx.uses_child_process = true;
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
        if !ctx.uses_node_test {
            ctx.uses_node_test = hir_module.imports.iter().any(|import| {
                let bare = import
                    .source
                    .strip_prefix("node:")
                    .unwrap_or(&import.source);
                bare == "test" || bare == "test/reporters"
            });
        }
        if debug_hir_uses_get_builtin_module(&hir_debug) {
            ctx.uses_get_builtin_module = true;
        }
        if hir_debug.contains("\"upgradeToTLS\"") {
            ctx.uses_upgrade_to_tls = true;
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
            ctx.needs_stdlib = true;
            ctx.native_module_imports.insert("readline".to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        debug_hir_uses_get_builtin_module, debug_hir_uses_regex,
        debug_hir_uses_string_normalization, debug_hir_uses_web_compression_stream,
        debug_hir_uses_zlib_brotli, debug_hir_uses_zlib_zstd, imports_fs_promises_glob,
    };
    use perry_hir::{Import, ImportSpecifier, Module, ModuleKind};

    #[test]
    fn regex_gate_detects_static_and_dynamic_path_matches_glob() {
        assert!(debug_hir_uses_regex(
            r#"PathWin32 { method: MatchesGlob, args: [] }"#
        ));
        assert!(debug_hir_uses_regex(
            r#"NativeMethodCall { module: String("path.win32"), method: String("matchesGlob"), args: [] }"#
        ));
        assert!(debug_hir_uses_regex(
            r#"NativeMethodCall { module: "bun", method: "Glob", args: [] }"#
        ));
    }

    #[test]
    fn zlib_codec_gates_detect_static_and_dynamic_tokens() {
        // Direct native-table lowering.
        assert!(debug_hir_uses_zlib_brotli(
            r#"NativeMethodCall { module: "zlib", method: "brotliCompressSync", args: [] }"#
        ));
        // Factory + constants spellings.
        assert!(debug_hir_uses_zlib_brotli(
            r#"NativeMethodCall { module: "zlib", method: "createBrotliDecompress" }"#
        ));
        assert!(debug_hir_uses_zlib_brotli(
            r#"PropertyGet { property: "BROTLI_PARAM_QUALITY" }"#
        ));
        assert!(debug_hir_uses_zlib_zstd(
            r#"NativeMethodCall { module: "zlib", method: "zstdCompressSync" }"#
        ));
        assert!(debug_hir_uses_zlib_zstd(
            r#"NativeMethodCall { module: "zlib", method: "createZstdCompress" }"#
        ));
        assert!(debug_hir_uses_zlib_zstd(
            r#"PropertyGet { property: "ZSTD_c_compressionLevel" }"#
        ));
        // A gzip-only program keeps both codec gates off — that's the size win.
        let gzip_only =
            r#"NativeMethodCall { module: "zlib", method: "gzipSync" } method: "gunzipSync""#;
        assert!(!debug_hir_uses_zlib_brotli(gzip_only));
        assert!(!debug_hir_uses_zlib_zstd(gzip_only));
    }

    #[test]
    fn web_compression_stream_gate_keys_on_the_constructor_not_the_format() {
        // Strings taken verbatim from `--print-hir` dumps, not guessed.
        // A runtime format: the literal "brotli" appears nowhere, which is
        // exactly what a zlib-style `contains("rotli")` detector would miss.
        let runtime_format = r#"New { class_name: "CompressionStream", args: [LocalGet(0)], type_args: [], byte_offset: 50, cap_args_appended: 0 }"#;
        assert!(!debug_hir_uses_zlib_brotli(runtime_format));
        assert!(debug_hir_uses_web_compression_stream(runtime_format));
        // DecompressionStream is checked on its own: its `c` is lowercase.
        assert!(debug_hir_uses_web_compression_stream(
            r#"New { class_name: "DecompressionStream", args: [String("deflate")] }"#
        ));
        // An alias lowers to a property read on globalThis.
        assert!(debug_hir_uses_web_compression_stream(
            r#"PropertyGet { object: GlobalGet(0), property: "CompressionStream", byte_offset: 0 }"#
        ));
        // A fetch-only program reads a response body but never names either
        // constructor — that is the ~820 KB encoder this gate keeps out.
        let fetch_only = r#"Call { callee: GlobalGet(3) } PropertyGet { property: "text" } PropertyGet { property: "body" }"#;
        assert!(!debug_hir_uses_web_compression_stream(fetch_only));
    }

    #[test]
    fn get_builtin_module_gate_detects_direct_and_extracted_calls() {
        assert!(debug_hir_uses_get_builtin_module(
            r#"NativeMethodCall { module: "process", method: "getBuiltinModule" }"#
        ));
        assert!(debug_hir_uses_get_builtin_module(
            r#"PropertyGet { property: "getBuiltinModule" }"#
        ));
        assert!(!debug_hir_uses_get_builtin_module(
            r#"NativeMethodCall { module: "process", method: "cwd" }"#
        ));
    }

    #[test]
    fn string_normalization_gate_covers_normalize_and_locale_compare() {
        assert!(debug_hir_uses_string_normalization(
            r#"PropertyGet { property: "normalize" }"#
        ));
        assert!(debug_hir_uses_string_normalization(
            r#"StringMethod { method: "localeCompare" }"#
        ));
        assert!(debug_hir_uses_string_normalization(
            r#"PropertyGet { property: "Collator" }"#
        ));
        assert!(!debug_hir_uses_string_normalization(
            r#"StringMethod { method: "toLowerCase" }"#
        ));
    }

    #[cfg(not(feature = "native-frontend-host"))]
    #[test]
    fn global_math_gate_needs_the_namespace_not_its_name() {
        for source in [
            "const cos = Math.cos; console.log(cos(0));",
            "const m = Math; console.log(m.max(1, 2));",
            "const { imul } = Math; console.log(imul(2, 3));",
            "console.log(Object.keys(Math).length);",
            "console.log((globalThis as any)[\"Math\"].PI);",
            "class C { f() { return Math.f16round; } } console.log(new C().f());",
        ] {
            assert!(detect_for_source(source).uses_global_math, "{source}");
        }
        for source in [
            "console.log(\"Math\");",
            "const name: string = process.argv[2] ?? \"world\"; console.log(`Hello, ${name}!`);",
            "console.log(Math.max(1, 2), Math.cos(0), Math.PI);",
        ] {
            assert!(!detect_for_source(source).uses_global_math, "{source}");
        }
    }

    #[cfg(not(feature = "native-frontend-host"))]
    #[test]
    fn native_browser_fetch_family_selects_no_stdlib() {
        for source in [
            "export const F = globalThis.fetch;",
            "export function f(u: string) { return fetch(u); }",
            "export function h() { return new Headers(); }",
            "class C { static make() { return class extends C { r() { return new Response(\"x\"); } }; } } export { C };",
        ] {
            let ast = perry_parser::parse_typescript(source, "entry.ts").expect("parse");
            let hir = perry_hir::lower_module(&ast, "entry", "/tmp/feature-detect/entry.ts")
                .expect("lower");
            // Perry's realm (the node/native targets): the fetch family is
            // perry-stdlib's `web-fetch`.
            let perry = detect_for_source(source);
            assert!(perry.uses_fetch && perry.needs_stdlib, "{source}");
            // The native-browser target: the same uses are the host realm's.
            let mut ctx =
                crate::commands::compile::CompilationContext::new(std::path::PathBuf::from("/tmp"));
            ctx.native_browser_code_type = Some(perry_hir::BrowserCodeType::Module);
            super::detect_optional_feature_usage(&mut ctx, &hir);
            assert!(!ctx.uses_fetch && !ctx.needs_stdlib, "{source}");
        }
    }

    /// A native-browser program reads every global from the host realm:
    /// `new Blob()`, `x instanceof File`, `BroadcastChannel`, `crypto` and the
    /// Web Streams constructors select no perry-stdlib feature.
    #[test]
    fn native_browser_globals_select_no_stdlib() {
        for source in [
            "export function b(d: string) { return new Blob([d]); }",
            "export function f(x: unknown) { return x instanceof Blob || x instanceof File; }",
            "export const c = new BroadcastChannel(\"x\");",
            "export function u() { return crypto.randomUUID(); }",
            "export function z() { return new CompressionStream(\"gzip\"); }",
        ] {
            let ast = perry_parser::parse_typescript(source, "entry.ts").expect("parse");
            let hir = perry_hir::lower_module(&ast, "entry", "/tmp/feature-detect/entry.ts")
                .expect("lower");
            let mut ctx =
                crate::commands::compile::CompilationContext::new(std::path::PathBuf::from("/tmp"));
            ctx.native_browser_code_type = Some(perry_hir::BrowserCodeType::Module);
            super::detect_optional_feature_usage(&mut ctx, &hir);
            assert!(
                !ctx.uses_fetch && !ctx.uses_global_webfetch && !ctx.needs_stdlib,
                "{source}"
            );
        }
    }

    pub(super) fn detect_for_source(source: &str) -> crate::commands::compile::CompilationContext {
        let ast = perry_parser::parse_typescript(source, "entry.ts").expect("parse");
        let hir =
            perry_hir::lower_module(&ast, "entry", "/tmp/feature-detect/entry.ts").expect("lower");
        let mut ctx =
            crate::commands::compile::CompilationContext::new(std::path::PathBuf::from("/tmp"));
        super::detect_optional_feature_usage(&mut ctx, &hir);
        ctx
    }

    #[test]
    fn promise_producers_without_a_promise_token_are_detected() {
        let computed = detect_for_source(
            r#"const a: any = Array; a[["from", "Async"].join("")]({ length: 0 });"#,
        );
        assert!(computed.uses_computed_member_keys);
        assert!(detect_for_source("new AsyncDisposableStack().disposeAsync();").uses_promises);
    }

    #[test]
    fn iterator_objects_are_detected() {
        for source in [
            "[1].values().map((x) => x);",
            "new Map([[1, 2]]).keys();",
            "const e = [1].entries();",
            "const i = [1][Symbol.iterator]();",
            "function* g() { yield 1; } g().take(1);",
            r#"for (const m of "a".matchAll(/a/g)) { console.log(m); }"#,
            "Iterator.from([1]).toArray();",
            "new URLSearchParams(\"a=1\").values();",
        ] {
            assert!(detect_for_source(source).uses_iterators, "{source}");
        }
        assert!(
            !detect_for_source("console.log([1, 2].map((x) => x * 2).filter((x) => x > 2));")
                .uses_iterators
        );
    }

    #[test]
    fn dynamic_string_method_names_are_detected() {
        // Every name the runtime's string dispatch answers, except `toString`
        // and `valueOf`, which `String.prototype` answers by itself.
        let names = "at charAt charCodeAt codePointAt slice match matchAll search concat \
            indexOf includes lastIndexOf startsWith endsWith toUpperCase toLowerCase trim \
            trimStart trimLeft trimEnd trimRight substring substr toLocaleLowerCase \
            toLocaleUpperCase repeat split replace replaceAll padStart padEnd normalize \
            localeCompare isWellFormed toWellFormed big blink bold fixed italics small \
            strike sub sup anchor link fontcolor fontsize";
        for name in names.split_whitespace() {
            for source in [
                format!("function f(s: any) {{ return s.{name}(1); }} f('a');"),
                format!("function f(s: any) {{ return s?.{name}(); }} f('a');"),
                format!("function f(s: any) {{ const m = s.{name}; return m; }} f('a');"),
            ] {
                assert!(detect_for_source(&source).uses_string_methods, "{source}");
            }
        }
        assert!(
            detect_for_source("function f(s: any) { return s[Symbol.iterator](); } f('a');")
                .uses_iterators
        );
        assert!(detect_for_source("Object.getOwnPropertyDescriptors(String.prototype);")
            .uses_string_methods);
        assert!(!detect_for_source(
            "let n = 1; console.log(`Count: ${n}`, n.toString(), [n].map((x) => x));"
        )
        .uses_string_methods);
    }

    #[test]
    fn collection_producers_are_detected() {
        for source in [
            "new Map();",
            "new Set([1]);",
            "new WeakMap();",
            "new WeakSet();",
            "const M = Map; new M();",
            "class C extends Set {} new C();",
            "Map.groupBy([1], (x) => x);",
            "Reflect.construct(Map, []);",
        ] {
            assert!(detect_for_source(source).uses_collections, "{source}");
        }
        assert!(!detect_for_source("console.log([1].flatMap((x) => [x]));").uses_collections);
    }

    #[test]
    fn bigint_views_select_the_bigint_producer() {
        for source in [
            "const b = new BigUint64Array(new Float64Array([-4]).buffer)[0]; console.log(String(b));",
            "const b = new BigInt64Array(2)[0]; console.log(String(b));",
            "const b = BigUint64Array.from([]); console.log(b.length);",
            "const v = new DataView(new ArrayBuffer(8)); console.log(String(v.getBigUint64(0)));",
        ] {
            assert!(detect_for_source(source).uses_bigint, "{source}");
        }
        assert!(!detect_for_source("console.log(new Float64Array(2)[0]);").uses_bigint);
    }

    #[test]
    fn emitter_members_do_not_select_process_hooks() {
        for source in [
            r#"import { EventEmitter } from "events"; const e = new EventEmitter(); e.on("x", () => {}); e.emit("x");"#,
            r#"const e = { on() {}, emit() {} }; e.on(); e.emit();"#,
            r#"console.log("stdin", "on", "emit", "kill");"#,
            r#"console.log(process.argv[2], process.env.HOME, process.pid);"#,
            r#"const m = { exports: {} }; process.dlopen(m, "addon.node");"#,
        ] {
            assert!(!detect_for_source(source).uses_os, "{source}");
        }
    }

    #[cfg(not(feature = "native-frontend-host"))]
    #[test]
    fn process_objects_and_operations_keep_process_hooks() {
        for source in [
            r#"process.on("beforeExit", () => {});"#,
            r#"const p = process; p.on("beforeExit", () => {});"#,
            r#"const p = process; p[process.argv[2]]("beforeExit", () => {});"#,
            r#"function subscribe(p: any) { p.on("beforeExit", () => {}); } subscribe(process);"#,
            r#"globalThis.process.on("beforeExit", () => {});"#,
            r#"const p = globalThis["process"]; p.on("beforeExit", () => {});"#,
            r#"import p from "node:process"; p.on("beforeExit", () => {});"#,
            r#"import { stdin } from "node:process"; console.log(stdin);"#,
            r#"const callback = () => { const p = process; p.on("beforeExit", () => {}); }; callback();"#,
            r#"class C { subscribe(p: any = process) { p.on("beforeExit", () => {}); } } new C().subscribe();"#,
            r#"console.log(process.stdin, process.stdout, process.stderr);"#,
            r#"const m = { exports: {} }; process.dlopen(m, String(process.stdin));"#,
        ] {
            assert!(detect_for_source(source).uses_os, "{source}");
        }
    }

    /// `process.report` is reached by a run-time key only through `process`
    /// itself: `process[k]`, or `process` used as a value that any code may
    /// index. An opaque key on another object in a module that names
    /// `process` does not select the diagnostics.
    #[test]
    fn diagnostics_follow_process_read_by_a_run_time_key() {
        use crate::commands::compile::dynamic_code::DynamicGroup;
        let reached = |source: &str| {
            detect_for_source(source)
                .reached_by_run_time_key
                .contains(&DynamicGroup::Diagnostics)
        };
        for source in [
            "const o: any = { a: 1 }; const k = process.argv[2] ?? \"a\"; console.log(o[k], process.env.HOME, process.platform);",
            "const a: any = [1, 2]; const k: any = process.argv[2]; process.stdout.write(String(a[k]));",
            "function pick(o: any, k: string) { return o[k]; } console.log(pick({ x: 1 }, process.argv[2] ?? \"x\"), process.cwd());",
        ] {
            assert!(!reached(source), "{source}");
        }
        for source in [
            "const k = process.argv[2] ?? \"report\"; console.log(typeof (process as any)[k]);",
            "const p: any = process; const k = process.argv[2] ?? \"report\"; console.log(typeof p[k]);",
            "function pick(o: any, k: string) { return o[k]; } console.log(typeof pick(process, process.argv[2] ?? \"report\"));",
            "import * as proc from \"node:process\"; const k = proc.argv[2] ?? \"report\"; console.log(typeof (proc as any)[k]);",
        ] {
            assert!(reached(source), "{source}");
        }
    }

    /// `performance.now()` alone names only the clock. Any other use of
    /// `performance` or `Performance` can observe or replace the object's
    /// members, so it selects the perf_hooks family.
    #[test]
    fn performance_now_alone_needs_only_the_clock() {
        for source in [
            "console.log(performance.now() >= 0);",
            "const t0 = performance.now(); const f = () => performance.now() - t0; console.log(f() >= 0);",
            "function clock() { return performance.now(); } console.log(clock() >= 0);",
        ] {
            let ctx = detect_for_source(source);
            assert!(ctx.uses_performance_now, "{source}");
            assert!(!ctx.uses_perf_hooks, "{source}");
            assert!(!ctx.uses_thread_codec, "{source}");
        }
        for source in [
            "performance.now = () => 1; console.log(performance.now());",
            "Object.defineProperty(performance, \"now\", { value: () => 1 }); console.log(performance.now());",
            "const p = performance; console.log(p.now());",
            "console.log(performance.timeOrigin > 0, performance.now());",
            "performance.mark(\"a\"); console.log(performance.now());",
            "const clock = performance.now.bind(performance); console.log(clock());",
            "(Performance as any).prototype.now = () => 1; console.log(performance.now());",
            "console.log(performance.now(1));",
            "console.log((globalThis as any)[\"performance\"].now());",
        ] {
            assert!(detect_for_source(source).uses_perf_hooks, "{source}");
        }
    }

    /// `process.report` named statically selects the diagnostics; a binding
    /// that is only called `report` does not.
    #[test]
    fn diagnostics_follow_process_report_not_a_binding_named_report() {
        for source in [
            "function readPixels(report: string) { return report.slice(1); } console.log(readPixels(\"x1\"), process.argv.length);",
            "const report = { rows: 1 }; console.log(report.rows, process.platform);",
        ] {
            assert!(!detect_for_source(source).uses_diagnostics, "{source}");
        }
        for source in [
            "console.log(typeof process.report.getReport);",
            "console.log(typeof process[\"report\"]);",
            "console.log(typeof (globalThis as any).process.report);",
            "import { report } from \"node:process\"; console.log(typeof report);",
            "import * as proc from \"process\"; console.log(typeof proc.report);",
            "const p: any = process; console.log(typeof p.report);",
        ] {
            assert!(detect_for_source(source).uses_diagnostics, "{source}");
        }
    }

    #[test]
    fn web_transform_constructors_enable_dispatch_before_codegen() {
        for constructor in [
            "CompressionStream",
            "DecompressionStream",
            "TextEncoderStream",
            "TextDecoderStream",
        ] {
            let args =
                if constructor.contains("Compression") || constructor.contains("Decompression") {
                    "\"gzip\""
                } else {
                    ""
                };
            for source in [
                format!("const stream = new {constructor}({args});"),
                format!("function make() {{ return new {constructor}({args}); }}"),
                format!("class C {{ make() {{ return new {constructor}({args}); }} }}"),
                format!("const Factory = {constructor}; const stream = new Factory({args});"),
            ] {
                let ctx = detect_for_source(&source);
                assert!(
                    ctx.needs_stdlib,
                    "dispatcher initialization missing: {source}"
                );
                assert!(
                    ctx.native_module_imports.contains("stream/web"),
                    "stream feature missing: {source}"
                );
            }
        }
        let control = detect_for_source("class C { make() { return {}; } }");
        assert!(!control.needs_stdlib);
        assert!(!control.native_module_imports.contains("stream/web"));
    }

    /// #11121: `@redis/client`'s `static parseURL` is the only URL use in its
    /// module. A token that exists only inside a class body must still enable
    /// the gates, or the dynamic `new ns.URL(u)` dispatcher arm is compiled out.
    #[test]
    fn url_use_only_inside_a_class_body_enables_the_url_gates() {
        let ctx = detect_for_source(
            r#"
const node_url_1 = require("node:url");
class C {
  static parseURL(url: string) {
    return new node_url_1.URL(url).hostname;
  }
}
"#,
        );
        assert!(ctx.uses_global_url, "global-url must be enabled");
        assert!(ctx.uses_url, "url-engine must be enabled");

        let control = detect_for_source("class C { static f(x: number) { return x + 1; } }\n");
        assert!(!control.uses_global_url && !control.uses_url);
    }

    /// #11560: `pathToFileURL(p)` returns a WHATWG URL whose `href` is a
    /// `URL.prototype` accessor, populated only under `global-url`. A program
    /// that reaches URLs only through a `node:url` factory used to leave the
    /// feature off, so `pathToFileURL(p).href` read `undefined` and every
    /// `import(pathToFileURL(p).href, { with: { type } })` failed.
    #[test]
    fn node_url_factory_enables_the_global_url_members() {
        for source in [
            "import { pathToFileURL } from \"node:url\";\nconsole.log(pathToFileURL(\"/tmp/x\").href);\n",
            "import * as url from \"url\";\nconsole.log(url.pathToFileURL(\"/tmp/x\").href);\n",
            "const url = require(\"node:url\");\nconsole.log(url.pathToFileURL(\"/tmp/x\").href);\n",
        ] {
            let ctx = detect_for_source(source);
            assert!(ctx.uses_global_url, "global-url must be enabled: {source}");
            assert!(ctx.uses_url, "url-engine must be enabled: {source}");
        }
    }

    #[test]
    fn url_engine_gate_covers_value_form_and_dynamic_require() {
        use super::debug_hir_uses_url_engine as uses;
        assert!(uses(
            r#"PropertyGet { object: LocalGet(25), property: "URL" }"#
        ));
        assert!(uses(r#"PropertyGet { property: "URLSearchParams" }"#));
        assert!(uses(
            r#"Call { callee: LocalGet(6), args: [String("node:url")] }"#
        ));
        assert!(uses(
            r#"Call { callee: LocalGet(6), args: [String("url")] }"#
        ));
        assert!(uses(
            r#"NativeMethodCall { module: "url", method: "fileURLToPath" }"#
        ));
        assert!(!uses(
            r#"Let { name: "baseUrl", init: Some(String("https://x")) }"#
        ));
    }

    #[cfg(not(feature = "native-frontend-host"))]
    #[test]
    fn intl_display_names_and_segmenter_gates_cover_computed_keys() {
        for source in [
            "const k = 'DisplayNames'; console.log(new (Intl as any)[k](['en'], { type: 'region' }).of('US'));\n",
            "const C = Reflect.get(Intl, 'DisplayNames'); console.log(new C(['en'], { type: 'region' }).of('US'));\n",
            "const { DisplayNames } = Intl; console.log(new DisplayNames(['en'], { type: 'region' }).of('US'));\n",
            // Deliberate over-approximation: the name alone selects the data.
            "console.log('DisplayNames');\n",
            // The text of a dynamic-code body names it inside a longer string.
            "const l = process.argv[2]; console.log(new Function('return new Intl.DisplayNames([\"' + l + '\"], { type: \"region\" })')());\n",
        ] {
            assert!(detect_for_source(source).uses_intl_display_names, "{source}");
        }
        let ctx =
            detect_for_source("const k = 'Segmenter'; console.log(typeof (Intl as any)[k]);\n");
        assert!(ctx.uses_intl_segmenter);
        let ctx = detect_for_source("console.log(new Intl.NumberFormat('en').format(1));\n");
        assert!(!ctx.uses_intl_display_names && !ctx.uses_intl_segmenter);
        let ctx = detect_for_source(
            "console.log(new Function('a', 'return a + ' + process.argv[2])(1));\n",
        );
        assert!(!ctx.uses_intl_display_names);
    }

    /// Same corpus for every gate: a class-body-only use of another token-grep
    /// gate that used to scan init+functions only.
    #[cfg(not(feature = "native-frontend-host"))]
    #[test]
    fn temporal_use_only_inside_a_class_body_enables_the_gate() {
        let ctx = detect_for_source(
            "class C { get now() { return (Temporal as any).Now.instant(); } }\n",
        );
        assert!(ctx.uses_temporal);
    }

    #[test]
    fn fs_promises_glob_gate_uses_import_provenance() {
        let mut module = Module::new("entry.ts");
        module.imports.push(Import {
            source: "node:fs/promises".to_string(),
            specifiers: vec![ImportSpecifier::Named {
                imported: "glob".to_string(),
                local: "findFiles".to_string(),
            }],
            is_native: true,
            module_kind: ModuleKind::NativeCompiled,
            resolved_path: None,
            type_only: false,
            runtime_erased: false,
            is_dynamic: false,
            is_deferred: false,
            is_dynamic_target: false,
            is_deferred_require: false,
            is_adopted_require: false,
        });
        assert!(imports_fs_promises_glob(&module));

        module.imports[0].source = "./util".to_string();
        assert!(
            !imports_fs_promises_glob(&module),
            "an unrelated named glob import must not retain the regex engine"
        );
    }
    #[cfg(not(feature = "native-frontend-host"))]
    #[test]
    fn json_format_keeps_namespace_selection_independent() {
        let format = detect_for_source(
            r#"
            class Printer { static print(pattern: string, value: any) {
                console.log(pattern, value);
            } }
            Printer.print(process.argv[2], {x: 1});
        "#,
        );
        assert!(format.uses_json_format);
        assert!(!format.uses_global_json);
        let direct = detect_for_source("console.log(JSON.stringify({x:1}));");
        assert!(direct.uses_json_format);
        assert!(!direct.uses_json_engine);
        assert!(!direct.uses_global_json);
        let namespace = detect_for_source("const j = JSON; console.log(j.stringify({x: 1}));");
        assert!(namespace.uses_global_json);
        let literal = detect_for_source("console.log(\"literal %j\");");
        assert!(!literal.uses_json_format && !literal.uses_global_json);
    }
    #[cfg(not(feature = "native-frontend-host"))]
    #[test]
    fn json_parser_selection_covers_producers_and_excludes_serialization() {
        for source in [
            "JSON.stringify({x:1}, null, 2);",
            "JSON.stringify({x:1}, (key, value) => value);",
            "JSON.isRawJSON({});",
        ] {
            let ctx = detect_for_source(source);
            assert!(ctx.uses_json_format, "{source}");
            assert!(!ctx.uses_json_engine && !ctx.uses_global_json, "{source}");
        }
        for source in [
            "JSON.parse('[1]');",
            "JSON.rawJSON('1');",
            "__perry_require_json_disk(process.argv[2]);",
        ] {
            assert!(detect_for_source(source).uses_json_engine, "{source}");
        }
        for source in [
            "JSON[process.argv[2]]('[1]');",
            "const parse = JSON.parse; parse('[1]');",
            "const j = JSON; function f(key) { return j[key]('[1]'); }",
        ] {
            assert!(detect_for_source(source).uses_global_json, "{source}");
        }
    }
    /// A sloppy function referenced only as a `new` callee gets a fresh
    /// `this`, so passing that `this` on does not hand out the global object.
    #[test]
    fn construct_only_sloppy_this_is_not_the_global() {
        for source in [
            "function Edge(cfg) { this.a = 1; cfg.add(this); } const e = new Edge({ add(o) { console.log(o); } }); console.log(e.a);",
            "function outer(cfg) { function Edge(c) { this.a = 1; c.add(this); } return new Edge(cfg); } console.log(outer({ add(o) { console.log(o); } }));",
            // A parameter that shares the name is another binding.
            "function Edge(cfg) { cfg.add(this); } function mk(Edge) { return Edge({ add() {} }); } new Edge({ add() {} }); mk(process.argv[2]);",
            "function Edge(cfg) { this.a = 1; cfg.add(this); } function mk(c) { return new Edge(c); } console.log(mk({ add() {} }), new Edge({ add() {} }));",
        ] {
            let ctx = detect_for_source(source);
            assert!(!ctx.uses_global_reflect && !ctx.uses_global_websocket, "{source}");
        }
    }
    /// Every other way to reach the function keeps the old behaviour: its
    /// `this` can be the global object.
    #[test]
    fn construct_only_sloppy_this_escapes_when_called_otherwise() {
        for source in [
            "function Edge(cfg) { cfg.add(this); } new Edge({ add() {} }); Edge({ add() {} });",
            "function Edge(cfg) { cfg.add(this); } new Edge({ add() {} }); Edge.call(undefined, { add() {} });",
            "function Edge(cfg) { cfg.add(this); } new Edge({ add() {} }); Edge.apply(undefined, [{ add() {} }]);",
            "function Edge(cfg) { cfg.add(this); } new Edge({ add() {} }); const b = Edge.bind(undefined); b({ add() {} });",
            "function Edge(cfg) { cfg.add(this); } new Edge({ add() {} }); module.exports = Edge;",
            "function Edge(cfg) { cfg.add(this); } new Edge({ add() {} }); [{ add() {} }].forEach(Edge);",
            "function Edge(cfg) { cfg.add(this); } new Edge({ add() {} }); const f = Edge; f({ add() {} });",
            "function Edge(cfg) { cfg.add(this); } new Edge({ add() {} }); const g = new Edge({ add() {} }).constructor; g({ add() {} });",
            "function Edge(cfg) { cfg.add(this); } const { \"constructor\": g } = new Edge({ add() {} }); g({ add() {} });",
            "function Edge(cfg) { cfg.add(this); } const { [\"constructor\"]: g } = new Edge({ add() {} }); g({ add() {} });",
            "function Edge(cfg) { cfg.add(this); } const g = Reflect.get(new Edge({ add() {} }), \"constructor\"); g({ add() {} });",
            "function Edge(cfg) { cfg.add(this); } const k = `constructor`; const g = new Edge({ add() {} })[k]; g({ add() {} });",
            "function Edge(cfg) { cfg.add(this); } new Edge({ add() {} }); console.log(eval('Edge')({ add() {} }));",
            "function plain() { return this; } console.log(plain()[process.argv[2]]);",
            "function Edge(cfg) { cfg.add(this); } function mk() { { function Edge(c) { c.add(this); } } return Edge({ add() {} }); } mk();",
        ] {
            let ctx = detect_for_source(source);
            assert!(ctx.uses_global_reflect && ctx.uses_global_websocket, "{source}");
        }
        // The global object itself, by key or as an argument.
        for source in [
            "console.log(globalThis[process.argv[2]]);",
            "function show(g) { console.log(g); } show(globalThis);",
        ] {
            let ctx = detect_for_source(source);
            assert!(
                ctx.uses_global_reflect && ctx.uses_global_websocket,
                "{source}"
            );
        }
    }
    #[test]
    fn a_literal_global_name_through_an_escaped_global_object_is_a_static_use() {
        for source in [
            r#"const g = globalThis; consume(g); console.log(Reflect.get(globalThis, "Temporal"));"#,
            r#"const g = globalThis; consume(g); console.log(g["Temporal"]);"#,
        ] {
            let ctx = detect_for_source(source);
            assert!(ctx.uses_temporal, "{source}");
        }
        for (source, url, intl) in [
            (
                r#"consume(globalThis); console.log(Reflect.get(globalThis, "URL"));"#,
                true,
                false,
            ),
            (
                r#"consume(globalThis); console.log(Reflect.get(globalThis, "URLSearchParams"));"#,
                true,
                false,
            ),
            (
                r#"consume(globalThis); console.log(Reflect.get(globalThis, "Intl"));"#,
                false,
                true,
            ),
        ] {
            let ctx = detect_for_source(source);
            assert_eq!(
                (ctx.uses_url, ctx.uses_intl_namespace),
                (url, intl),
                "{source}"
            );
        }
        // A run-time key stays run-time reach.
        let ctx = detect_for_source(
            "consume(globalThis); console.log(Reflect.get(globalThis, process.argv[2]));",
        );
        assert!(!ctx.uses_temporal && ctx.global_object_escapes);
    }

    #[test]
    fn a_global_object_escape_alone_is_not_a_static_ipc_use() {
        let ctx = detect_for_source("const host = globalThis; console.log(host[process.argv[2]]);");
        assert!(ctx.global_object_escapes && !ctx.uses_proc_ipc);
    }

    #[cfg(not(feature = "native-frontend-host"))]
    #[test]
    fn escaped_globals_keep_json_namespace_available() {
        for source in [
            "const host = globalThis; const j = host[process.argv[2]]; console.log(j.stringify({x:1}));",
            "function host() { return this; } const j = host()[process.argv[2]]; console.log(j.stringify({x:1}));",
            "const host = function () { return this; }; console.log(host()[process.argv[2]]);",
        ] {
            let ctx = detect_for_source(source);
            assert!(ctx.uses_global_json, "{source}");
            // The reach the source never names is recorded apart from the
            // static uses, so `perry.dynamicCode.exclude` can leave it out.
            assert!(ctx.global_object_escapes, "{source}");
            // `uses_diagnostics` can still come from a computed member read
            // next to `process`; that one is a static signal.
            assert!(!ctx.uses_temporal, "{source}");
            assert!(!ctx.uses_intl_namespace && !ctx.uses_url, "{source}");
            // Every namespace and web member table is reachable by the key.
            for (on, name) in [
                (ctx.uses_global_math, "math"),
                (ctx.uses_global_reflect, "reflect"),
                (ctx.uses_global_atomics, "atomics"),
                (ctx.uses_global_url, "url"),
                (ctx.uses_global_text, "text"),
                (ctx.uses_global_websocket, "websocket"),
                (ctx.uses_global_webcrypto, "webcrypto"),
                (ctx.uses_global_webfetch, "webfetch"),
            ] {
                assert!(on, "{name}: {source}");
            }
        }
        let control = detect_for_source("console.log(globalThis.Math === Math);");
        assert!(!control.uses_global_reflect && !control.uses_global_websocket);
        assert!(
            detect_for_source(
                "const j = globalThis[process.argv[2]]; console.log(j.stringify({x:1}));"
            )
            .uses_global_json
        );
        assert!(
            !detect_for_source("const max = Math.max; console.log(max(1,2));").uses_global_json
        );
        let strict_receiver = detect_for_source("class C { identity() { return this; } } console.log(new C().identity().constructor.name);");
        assert!(!strict_receiver.uses_global_json);
    }
    #[test]
    fn program_feature_detection_retains_imported_enum_producers() {
        use std::path::PathBuf;
        for producer_present in [false, true] {
            let consumer_path = "/tmp/a-consumer.ts";
            let producer_path = "/tmp/z-producer.ts";
            let ast = perry_parser::parse_typescript(
                "import { Priority } from './z-producer'; console.log(new Date(0).getTime()); function read(key: string) { return Priority[key]; }",
                consumer_path,
            ).unwrap();
            let mut consumer = perry_hir::lower_module(&ast, "consumer", consumer_path).unwrap();
            consumer
                .imports
                .iter_mut()
                .find(|i| i.source == "./z-producer")
                .unwrap()
                .resolved_path = Some(producer_path.into());
            let mut ctx = crate::commands::compile::CompilationContext::new(PathBuf::from("/tmp"));
            ctx.native_modules
                .insert(PathBuf::from(consumer_path), consumer);
            if producer_present {
                let ast = perry_parser::parse_typescript(
                    "export enum Priority { Low = 0, High = 1 }",
                    producer_path,
                )
                .unwrap();
                let producer = perry_hir::lower_module(&ast, "producer", producer_path).unwrap();
                ctx.native_modules
                    .insert(PathBuf::from(producer_path), producer);
            }
            super::detect_program_optional_feature_usage(&mut ctx);
            assert!(ctx.uses_date);
            assert_eq!(ctx.uses_computed_member_keys, !producer_present);
            assert_eq!(ctx.temporal_reached(), !producer_present);
            assert_eq!(
                ctx.native_modules.len(),
                if producer_present { 2 } else { 1 }
            );
        }
    }

    /// MATHC4: the runtime features selected through the pre-pick view plus
    /// the re-scan of a module whose pick kept generic calls equal the
    /// features of the final HIR, and no gate of the final HIR is missing, at both ends of the pick (every pair generic, every
    /// pair intrinsic), on the namespace-verdict fixtures.
    #[cfg(not(feature = "native-frontend-host"))]
    #[test]
    fn mathc4_pair_features_equal_the_final_hir() {
        fn flags(ctx: &crate::commands::compile::CompilationContext) -> Vec<(&'static str, bool)> {
            vec![
                ("needs_wasm_runtime", ctx.needs_wasm_runtime),
                ("needs_ui", ctx.needs_ui),
                ("needs_plugins", ctx.needs_plugins),
                ("needs_stdlib", ctx.needs_stdlib),
                ("needs_geisterhand", ctx.needs_geisterhand),
                (
                    "uses_data_url_dynamic_import",
                    ctx.uses_data_url_dynamic_import,
                ),
                (
                    "uses_dynamic_import_options",
                    ctx.uses_dynamic_import_options,
                ),
                ("uses_fetch", ctx.uses_fetch),
                ("uses_crypto_builtins", ctx.uses_crypto_builtins),
                ("uses_zlib_brotli", ctx.uses_zlib_brotli),
                ("uses_zlib_zstd", ctx.uses_zlib_zstd),
                (
                    "uses_web_compression_stream",
                    ctx.uses_web_compression_stream,
                ),
                ("uses_regex", ctx.uses_regex),
                ("uses_temporal", ctx.uses_temporal),
                ("uses_event_emitter", ctx.uses_event_emitter),
                ("uses_url", ctx.uses_url),
                ("uses_string_normalize", ctx.uses_string_normalize),
                ("uses_intl_segmenter", ctx.uses_intl_segmenter),
                ("uses_intl_display_names", ctx.uses_intl_display_names),
                ("uses_intl_namespace", ctx.uses_intl_namespace),
                ("uses_global_math", ctx.uses_global_math),
                ("uses_global_json", ctx.uses_global_json),
                ("uses_json_format", ctx.uses_json_format),
                ("uses_json_engine", ctx.uses_json_engine),
                ("uses_computed_member_keys", ctx.uses_computed_member_keys),
                (
                    "uses_date_computed_member_keys",
                    ctx.uses_date_computed_member_keys,
                ),
                (
                    "uses_file_handle_capability",
                    ctx.uses_file_handle_capability,
                ),
                ("uses_bun_file_capability", ctx.uses_bun_file_capability),
                ("uses_turnloop", ctx.uses_turnloop),
                ("uses_bigint", ctx.uses_bigint),
                ("uses_proxy", ctx.uses_proxy),
                ("uses_global_reflect", ctx.uses_global_reflect),
                ("uses_global_atomics", ctx.uses_global_atomics),
                ("uses_global_url", ctx.uses_global_url),
                ("uses_global_text", ctx.uses_global_text),
                ("uses_global_websocket", ctx.uses_global_websocket),
                ("uses_global_webcrypto", ctx.uses_global_webcrypto),
                ("uses_global_webfetch", ctx.uses_global_webfetch),
                ("uses_proc_ipc", ctx.uses_proc_ipc),
                ("uses_intl_locale", ctx.uses_intl_locale),
                ("uses_intl_datetime", ctx.uses_intl_datetime),
                ("uses_diagnostics", ctx.uses_diagnostics),
                ("uses_dgram", ctx.uses_dgram),
                ("uses_child_process", ctx.uses_child_process),
                ("uses_node_test", ctx.uses_node_test),
                ("uses_get_builtin_module", ctx.uses_get_builtin_module),
                ("global_object_escapes", ctx.global_object_escapes),
                ("uses_upgrade_to_tls", ctx.uses_upgrade_to_tls),
                ("uses_dns", ctx.uses_dns),
                ("needs_thread", ctx.needs_thread),
            ]
        }
        fn imports(ctx: &crate::commands::compile::CompilationContext) -> Vec<String> {
            ctx.native_module_imports
                .iter()
                .map(|s| s.to_string())
                .collect()
        }
        let mut set = perry_hir::PatchedBuiltins::default();
        set.namespace_pairs = true;
        perry_hir::set_patched_builtins(std::sync::Arc::new(set));
        for source in [
            include_str!("../../../../../../tests/parity/language/math/test_gap_ns_verdict_k_after.ts"),
            include_str!("../../../../../../tests/parity/language/math/test_gap_ns_verdict_k_chain.ts"),
            include_str!("../../../../../../tests/parity/language/math/test_gap_ns_verdict_k_defprop.ts"),
            include_str!("../../../../../../tests/parity/language/math/test_gap_ns_verdict_k_globalkey.ts"),
            include_str!("../../../../../../tests/parity/language/math/test_gap_ns_verdict_k_global.ts"),
            include_str!("../../../../../../tests/parity/language/math/test_gap_ns_verdict_k_local.ts"),
            include_str!("../../../../../../tests/parity/language/math/test_gap_ns_verdict_k_nowrite.ts"),
            include_str!("../../../../../../tests/parity/language/math/test_gap_ns_verdict_r_alias.ts"),
            include_str!("../../../../../../tests/parity/language/math/test_gap_ns_verdict_r_assign.ts"),
            include_str!("../../../../../../tests/parity/language/math/test_gap_ns_verdict_r_computed.ts"),
            include_str!("../../../../../../tests/parity/language/math/test_gap_ns_verdict_r_escape_alias.ts"),
            include_str!("../../../../../../tests/parity/language/math/test_gap_ns_verdict_r_escape.ts"),
            "console.log(globalThis.JSON.parse(process.argv[2] ?? \"1\"), Reflect.ownKeys(new Proxy({}, {})), Math.cos(0));",
        ] {
            let ast = perry_parser::parse_typescript(source, "entry.ts").expect("parse");
            let lowered =
                perry_hir::lower_module(&ast, "entry", "/tmp/feature-detect/entry.ts").expect("lower");
            assert!(super::intrinsic_view(&lowered).is_some(), "no pair: {source}");
            let path = std::path::PathBuf::from("/tmp/feature-detect/entry.ts");
            for all_generic in [true, false] {
                let mut ctx =
                    crate::commands::compile::CompilationContext::new(std::path::PathBuf::from("/tmp"));
                ctx.native_modules.insert(path.clone(), lowered.clone());
                super::detect_program_optional_feature_usage(&mut ctx);
                let module = ctx.native_modules.get_mut(&path).unwrap();
                let kept = if all_generic {
                    perry_hir::namespace_pairs::pick_namespace_pair_arms(
                        module,
                        &Default::default(),
                        &Default::default(),
                        &Default::default(),
                    )
                } else {
                    perry_hir::namespace_pairs::take_intrinsic_arms(module);
                    0
                };
                assert_eq!(kept > 0, all_generic, "{source}");
                super::detect_kept_generic_calls(&mut ctx, &if kept > 0 { vec![path.clone()] } else { vec![] });
                let mut fin =
                    crate::commands::compile::CompilationContext::new(std::path::PathBuf::from("/tmp"));
                fin.native_modules.insert(path.clone(), ctx.native_modules[&path].clone());
                super::detect_program_optional_feature_usage(&mut fin);
                // No gate the final HIR turns on is missing.
                let dropped: Vec<_> =
                    flags(&ctx).into_iter().zip(flags(&fin)).filter(|(a, b)| b.1 && !a.1).collect();
                assert!(dropped.is_empty(), "all_generic={all_generic}: {dropped:?}: {source}");
                // The runtime features selected are those of the final HIR (a
                // gate the view adds, `uses_json_format` of an intrinsic
                // `JSON.stringify` kept generic, is subsumed by the JSON
                // namespace its generic call selects).
                let none = std::collections::BTreeSet::new();
                let runtime = |c: &crate::commands::compile::CompilationContext| {
                    crate::commands::compile::optimized_libs::auto_optimized_cross_features(c, &none, &[])
                };
                assert_eq!(runtime(&ctx), runtime(&fin), "all_generic={all_generic}: {source}");
                assert_eq!(imports(&ctx), imports(&fin), "all_generic={all_generic}: {source}");
            }
        }
        perry_hir::set_patched_builtins(std::sync::Arc::new(perry_hir::PatchedBuiltins::default()));
    }
}
