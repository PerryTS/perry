//! Feature gates that walk a module's imports and lowered expressions.

use super::usage;

pub(super) fn imports_fs_promises_glob(hir_module: &perry_hir::Module) -> bool {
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

/// Whether `found` holds for one of the expression roots of `module`'s
/// lowered code: statements of the init, functions and class bodies,
/// parameter defaults, decorators, field initializers and computed keys.
/// `found` descends into an expression itself (closure bodies included,
/// through [`stmts_any_expr`]).
pub(super) fn module_any_expr(
    module: &perry_hir::Module,
    found: &mut dyn FnMut(&perry_hir::Expr) -> bool,
) -> bool {
    usage::module(module, &mut |expr, _discarded| found(expr))
}

pub(super) fn stmts_any_expr(
    stmts: &[perry_hir::Stmt],
    found: &mut dyn FnMut(&perry_hir::Expr) -> bool,
) -> bool {
    stmts
        .iter()
        .any(|stmt| perry_hir::walker::stmt_any_expr(stmt, &mut |e| found(e)))
}

/// The HIR debug text reads the global object other than for `console` or
/// `Math`, which lead to no other global: the lowering writes that read itself
/// as the generic half of a guarded call (`NamespacePatched`).
pub(super) fn reads_global_object(hir_debug: &str) -> bool {
    let reads = |text: &str| hir_debug.matches(text).count();
    reads("GlobalThisExpr")
        > ["console", "Math"]
            .iter()
            .map(|name| reads(&format!("object: GlobalThisExpr, property: \"{name}\"")))
            .sum()
}

/// A BigInt64/BigUint64 view lowers to a numeric `kind` that the HIR debug
/// text never spells by name, yet every element read produces a BigInt.
pub(super) fn module_uses_bigint_typed_array(module: &perry_hir::Module) -> bool {
    use perry_hir::Expr;
    use perry_hir::walker::walk_expr_children;
    use perry_hir::{TYPED_ARRAY_KIND_BIGINT64, TYPED_ARRAY_KIND_BIGUINT64};

    fn uses(expr: &Expr) -> bool {
        match expr {
            Expr::TypedArrayNew { kind, .. } | Expr::NativeArenaView { kind, .. }
                if matches!(
                    *kind,
                    TYPED_ARRAY_KIND_BIGINT64 | TYPED_ARRAY_KIND_BIGUINT64
                ) =>
            {
                return true;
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
pub(super) fn module_uses_global_math(module: &perry_hir::Module) -> bool {
    use perry_hir::Expr;
    use perry_hir::walker::walk_expr_children;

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
                return true;
            }
            Expr::IndexGet { index, .. } | Expr::RegionOut { index, .. } if matches!(index.as_ref(), Expr::String(s) if s == "Math") =>
            {
                return true;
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
pub(super) fn module_uses_process_object(module: &perry_hir::Module) -> bool {
    use perry_hir::Expr;
    use perry_hir::walker::walk_expr_children;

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
pub(super) fn process_ref(expr: &perry_hir::Expr) -> bool {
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
pub(super) fn module_reads_process_by_value(module: &perry_hir::Module) -> bool {
    use perry_hir::Expr;
    use perry_hir::walker::walk_expr_children;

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

/// Whether the module reads a member of `process` under a key that is not a
/// literal: it may read `getBuiltinModule`, and then load any builtin.
pub(super) fn module_reads_process_by_key(module: &perry_hir::Module) -> bool {
    use perry_hir::Expr;
    use perry_hir::walker::walk_expr_children;

    fn reads(expr: &Expr) -> bool {
        match expr {
            Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. }
                if process_ref(object) && !matches!(index.as_ref(), Expr::String(_)) =>
            {
                return true;
            }
            Expr::Closure { body, .. } if stmts_any_expr(body, &mut reads) => return true,
            _ => {}
        }
        let mut found = false;
        walk_expr_children(expr, &mut |child| found |= reads(child));
        found
    }

    module_any_expr(module, &mut reads)
}

/// Whether the module registers a listener on `process` for an event it does
/// not name with a literal, so it may be any event. `process?.on(..)` holds
/// `process` in a scoped temporary.
pub(super) fn module_registers_computed_process_event(module: &perry_hir::Module) -> bool {
    use perry_hir::Expr;

    fn listener_method(method: &str) -> bool {
        matches!(
            method,
            "on" | "once" | "addListener" | "prependListener" | "prependOnceListener"
        )
    }
    fn computed(event: Option<&Expr>) -> bool {
        event.is_some_and(|event| !matches!(event, Expr::String(_)))
    }
    fn process_or(object: &Expr, temps: &[perry_hir::types::LocalId]) -> bool {
        process_ref(object)
            || matches!(object, Expr::GlobalGet(0))
            || matches!(object, Expr::LocalGet(id) if temps.contains(id))
    }
    fn registers(expr: &Expr, temps: &mut Vec<perry_hir::types::LocalId>) -> bool {
        let found = match expr {
            Expr::ScopedTemp { id, value, .. } => {
                if process_or(value, temps) {
                    temps.push(*id);
                }
                false
            }
            Expr::ProcessOn { event, .. } | Expr::ProcessOnce { event, .. } => {
                computed(Some(event))
            }
            Expr::NativeMethodCall {
                module,
                method,
                args,
                ..
            } => {
                matches!(
                    module.as_str(),
                    "process" | "process.default" | "process.namespace"
                ) && listener_method(method)
                    && computed(args.first())
            }
            Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. } => {
                matches!(callee.as_ref(), Expr::PropertyGet { object, property, .. }
                    if listener_method(property) && process_or(object, temps))
                    && computed(args.first())
            }
            Expr::Closure { body, .. } => stmts_any_expr(body, &mut |e| registers(e, temps)),
            _ => false,
        };
        found || {
            let mut found = false;
            perry_hir::walker::walk_expr_children(expr, &mut |child| {
                found |= registers(child, temps);
            });
            found
        }
    }
    let mut temps = Vec::new();
    module_any_expr(module, &mut |expr| registers(expr, &mut temps))
}

/// The `performance.now()` sites of the module
/// (`perry_hir::folded_call::global_performance_now`), counted once per
/// source position. Each spells `"performance"` once in the HIR debug text,
/// so a text count above this number is another use of `performance`. A site
/// the walk misses, or two sites at one position, only make that count larger.
pub(super) fn performance_now_calls(module: &perry_hir::Module) -> usize {
    use perry_hir::Expr;
    use perry_hir::walker::walk_expr_children;

    fn visit(expr: &Expr, sites: &mut std::collections::BTreeSet<u32>) {
        if let Expr::Call { callee, args, .. } = expr
            && perry_hir::folded_call::global_performance_now(callee, args)
        {
            if let Expr::PropertyGet { object, .. } = callee.as_ref()
                && let Expr::PropertyGet { byte_offset, .. } = object.as_ref()
            {
                sites.insert(*byte_offset);
            }
            return;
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
pub(super) fn module_names_process_report(module: &perry_hir::Module) -> bool {
    use perry_hir::Expr;
    use perry_hir::walker::walk_expr_children;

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

pub(super) fn module_uses_webassembly_namespace(module: &perry_hir::Module) -> bool {
    use perry_hir::Expr;
    use perry_hir::walker::walk_expr_children;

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
            && property == "WebAssembly"
            && is_global_receiver(object)
        {
            return true;
        }
        // Computed keys can still be locals here, before constant propagation.
        // The caller retains the WebAssembly token guard for these reads.
        if let Expr::IndexGet { object, .. } | Expr::RegionOut { object, .. } = expr
            && is_global_receiver(object)
        {
            return true;
        }
        // Expression descent visits closure defaults, but not closure bodies.
        if let Expr::Closure { body, .. } = expr
            && stmts_any_expr(body, &mut expr_uses_namespace)
        {
            return true;
        }
        let mut found = false;
        walk_expr_children(expr, &mut |child| {
            found = found || expr_uses_namespace(child);
        });
        found
    }

    module_any_expr(module, &mut expr_uses_namespace)
}

pub(super) fn module_uses_json_format(module: &perry_hir::Module) -> bool {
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
        if let Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. } = expr
            && let Expr::PropertyGet {
                object, property, ..
            } = callee.as_ref()
            && let Some(offset) = formatter_offset(property)
        {
            // The callee is consumed here, rather than escaping as a
            // function value. A single argument cannot substitute %j.
            return format_args_need_json(args, offset)
                || (!namespace_value(object) && expr_uses_json_format(object))
                || args.iter().any(expr_uses_json_format);
        }
        if let Expr::NativeMethodCall {
            module,
            method,
            args,
            object,
            ..
        } = expr
            && matches!(module.trim_start_matches("node:"), "util" | "console")
            && let Some(offset) = formatter_offset(method)
        {
            return format_args_need_json(args, offset)
                || object.as_deref().is_some_and(expr_uses_json_format)
                || args.iter().any(expr_uses_json_format);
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
        if let Expr::Closure { body, .. } = expr
            && stmts_use_json_format(body)
        {
            return true;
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

/// Whether the module may read the global `crypto` object in any form: `crypto`
/// (class bodies included), `globalThis.crypto`, `globalThis["crypto"]`, and
/// `x.crypto` / `const { crypto } = x` in a module that also uses the global
/// object as a value (`x` may be it).
pub(super) fn module_reads_crypto_of_global_object(module: &perry_hir::Module) -> bool {
    use perry_hir::Expr;
    use perry_hir::walker::walk_expr_children;

    #[derive(Default)]
    struct Seen {
        read: bool,
        global_object: bool,
        crypto_member: bool,
    }

    fn is_global_object(expr: &Expr) -> bool {
        matches!(expr, Expr::GlobalThisExpr)
            || matches!(expr, Expr::PropertyGet { object, property, .. }
                if matches!(object.as_ref(), Expr::GlobalGet(0))
                    && matches!(property.as_str(), "globalThis" | "global" | "self"))
    }

    fn visit(expr: &Expr, seen: &mut Seen) -> bool {
        let receiver = match expr {
            Expr::PropertyGet {
                object, property, ..
            } if property == "crypto" => Some(object),
            Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } if matches!(index.as_ref(), Expr::String(key) if key == "crypto") => {
                Some(object)
            }
            _ => None,
        };
        if let Some(object) = receiver {
            seen.crypto_member = true;
            seen.read |= matches!(object.as_ref(), Expr::GlobalGet(0)) || is_global_object(object);
        }
        seen.global_object |= is_global_object(expr);
        if let Expr::Closure { body, .. } = expr {
            stmts_any_expr(body, &mut |e| visit(e, seen));
        }
        walk_expr_children(expr, &mut |child| {
            if !seen.read {
                visit(child, seen);
            }
        });
        seen.read
    }

    let mut seen = Seen::default();
    module_any_expr(module, &mut |expr| visit(expr, &mut seen))
        || (seen.global_object && seen.crypto_member)
}
