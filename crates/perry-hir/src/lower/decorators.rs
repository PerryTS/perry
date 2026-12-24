//! AST to HIR lowering — extracted from `lower/mod.rs` (issue #1101).
//!
//! Pure mechanical split: no logic changes. Helpers keep their original
//! visibility and are re-exported from `lower/mod.rs` so the existing
//! `expr_*` submodules and the rest of the crate keep compiling unchanged.

use crate::types::{FunctionType, Type};

use super::*;
use crate::ir::*;

pub(crate) fn append_legacy_decorator_init_for_class(
    ctx: &mut LoweringContext,
    init: &mut Vec<Stmt>,
    class: &Class,
) {
    let has_param_decorators = class
        .constructor
        .as_ref()
        .map(|ctor| ctor.params.iter().any(|p| !p.decorators.is_empty()))
        .unwrap_or(false);
    let has_method_decorators = class.methods.iter().any(method_has_legacy_decorators)
        || class
            .static_methods
            .iter()
            .any(method_has_legacy_decorators);
    let has_property_decorators = class.fields.iter().any(field_has_legacy_decorators)
        || class.static_fields.iter().any(field_has_legacy_decorators);
    if class.decorators.is_empty()
        && !has_param_decorators
        && !has_method_decorators
        && !has_property_decorators
    {
        return;
    }

    if let Some(ctor) = &class.constructor {
        let param_types = ctor
            .params
            .iter()
            .map(|p| type_metadata_expr(&p.ty))
            .collect();
        init.push(Stmt::Expr(Expr::ReflectDefineMetadata {
            key: Box::new(Expr::String("design:paramtypes".to_string())),
            value: Box::new(Expr::Array(param_types, None)),
            target: Box::new(Expr::ClassRef(class.name.clone())),
            property_key: None,
        }));
    }

    if let Some(ctor) = &class.constructor {
        for (index, param) in ctor.params.iter().enumerate().rev() {
            append_decorator_invocations(
                ctx,
                init,
                &param.decorators,
                vec![
                    Expr::ClassRef(class.name.clone()),
                    Expr::Undefined,
                    Expr::Number(index as f64),
                ],
            );
        }
    }

    for method in &class.methods {
        append_method_decorator_init(ctx, init, class, method, false);
    }
    for method in &class.static_methods {
        append_method_decorator_init(ctx, init, class, method, true);
    }
    for field in &class.fields {
        append_property_decorator_init(ctx, init, class, field, false);
    }
    for field in &class.static_fields {
        append_property_decorator_init(ctx, init, class, field, true);
    }

    append_class_decorator_invocations(
        ctx,
        init,
        &class.decorators,
        &class.name,
        vec![Expr::ClassRef(class.name.clone())],
    );
}

fn method_has_legacy_decorators(method: &Function) -> bool {
    !method.decorators.is_empty() || method.params.iter().any(|p| !p.decorators.is_empty())
}

fn field_has_legacy_decorators(field: &ClassField) -> bool {
    !field.decorators.is_empty()
}

/// The `target` a legacy member decorator receives (#9467).
///
/// `tsc` emits `__decorate([...], C.prototype, "m", desc)` for an INSTANCE
/// member and `__decorate([...], C, "s", desc)` for a STATIC one, and the
/// `design:*` metadata rides the same target.
///
/// `Class.prototype` is read as an ordinary `PropertyGet` on the class ref,
/// which the class-ref arm of `js_object_get_field_by_name` materializes as
/// the reflective decl-prototype object (`class_decl_prototype_value`) — the
/// same object `C.prototype` answers with everywhere else, so
/// `target === C.prototype` and `target.constructor === C` both hold.
fn member_decorator_target(class: &Class, is_static: bool) -> Expr {
    if is_static {
        Expr::ClassRef(class.name.clone())
    } else {
        Expr::PropertyGet {
            byte_end: 0,
            object: Box::new(Expr::ClassRef(class.name.clone())),
            property: "prototype".to_string(),
            byte_offset: 0,
        }
    }
}

fn append_property_decorator_init(
    ctx: &mut LoweringContext,
    out: &mut Vec<Stmt>,
    class: &Class,
    field: &ClassField,
    is_static: bool,
) {
    if field.decorators.is_empty() {
        return;
    }

    // `design:type` rides the decorator's own target — `Class.prototype` for
    // an instance member, the constructor for a static one (#9467) — which is
    // where class-transformer reads it back
    // (`Reflect.getMetadata("design:type", SomeClass.prototype, prop)`). The
    // runtime metadata store folds prototype targets onto the class key (see
    // `proxy/metadata.rs::normalize_target_bits`), so the historical
    // `getMetadata(..., Class, prop)` reads locked in by
    // typescript/decorators/decorators-legacy-property-metadata.ts keep resolving too.
    let target = member_decorator_target(class, is_static);
    out.push(Stmt::Expr(Expr::ReflectDefineMetadata {
        key: Box::new(Expr::String("design:type".to_string())),
        value: Box::new(type_metadata_expr(&field.ty)),
        target: Box::new(target.clone()),
        property_key: Some(Box::new(Expr::String(field.name.clone()))),
    }));

    append_decorator_invocations(
        ctx,
        out,
        &field.decorators,
        vec![target, Expr::String(field.name.clone())],
    );
}

fn append_method_decorator_init(
    ctx: &mut LoweringContext,
    out: &mut Vec<Stmt>,
    class: &Class,
    method: &Function,
    is_static: bool,
) {
    if !method_has_legacy_decorators(method) {
        return;
    }

    // #9467: `Class.prototype` for an instance method, the constructor for a
    // static one — the target of the method decorator, its parameter
    // decorators, and their `design:paramtypes` alike (one `__decorate` call
    // in `tsc`'s emit carries all three).
    let target = member_decorator_target(class, is_static);
    if method.params.iter().any(|p| !p.decorators.is_empty()) || !method.decorators.is_empty() {
        let param_types = method
            .params
            .iter()
            .map(|p| type_metadata_expr(&p.ty))
            .collect();
        out.push(Stmt::Expr(Expr::ReflectDefineMetadata {
            key: Box::new(Expr::String("design:paramtypes".to_string())),
            value: Box::new(Expr::Array(param_types, None)),
            target: Box::new(target.clone()),
            property_key: Some(Box::new(Expr::String(method.name.clone()))),
        }));
    }

    for (index, param) in method.params.iter().enumerate().rev() {
        append_decorator_invocations(
            ctx,
            out,
            &param.decorators,
            vec![
                target.clone(),
                Expr::String(method.name.clone()),
                Expr::Number(index as f64),
            ],
        );
    }

    let descriptor = Expr::Object(vec![(
        "value".to_string(),
        Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::ExternFuncRef {
                name: "js_class_prototype_method_value".to_string(),
                param_types: Vec::new(),
                return_type: Type::Any,
            }),
            args: vec![
                Expr::ClassRef(class.name.clone()),
                Expr::String(method.name.clone()),
            ],
            type_args: Vec::new(),
            byte_offset: method.byte_offset,
            callee_text: None,
        },
    )]);
    append_decorator_invocations(
        ctx,
        out,
        &method.decorators,
        vec![target, Expr::String(method.name.clone()), descriptor],
    );
}

fn append_decorator_invocations(
    ctx: &mut LoweringContext,
    out: &mut Vec<Stmt>,
    decorators: &[Decorator],
    invocation_args: Vec<Expr>,
) {
    append_decorator_invocations_inner(ctx, out, decorators, invocation_args, None);
}

/// Same as `append_decorator_invocations`, but each non-`Reflect.metadata`
/// invocation captures its return value and throws a `TypeError` if it is
/// anything other than `undefined`. Used for class decorators, where TS
/// allows the decorator to return a replacement class but Perry does not
/// install the replacement (the lowered class is fixed in the IR). Throwing
/// on a non-`undefined` return surfaces the silent-failure case the
/// maintainer flagged on PR #754 (`@Memoize`, `@Throttle`, GraphQL resolver
/// wrappers, etc.).
fn append_class_decorator_invocations(
    ctx: &mut LoweringContext,
    out: &mut Vec<Stmt>,
    decorators: &[Decorator],
    class_name: &str,
    invocation_args: Vec<Expr>,
) {
    append_decorator_invocations_inner(ctx, out, decorators, invocation_args, Some(class_name));
}

fn append_decorator_invocations_inner(
    ctx: &mut LoweringContext,
    out: &mut Vec<Stmt>,
    decorators: &[Decorator],
    invocation_args: Vec<Expr>,
    class_name_for_replacement_check: Option<&str>,
) {
    let mut callees: Vec<(Expr, String, u32)> = Vec::with_capacity(decorators.len());
    for (index, dec) in decorators.iter().enumerate() {
        if dec.is_reflect_metadata {
            append_reflect_metadata_decorator(out, dec, &invocation_args);
            continue;
        }
        let base = decorator_callee_expr(ctx, &dec.name);
        // The decorators run after all of them are evaluated, and the arguments
        // of a later one can assign this binding: keep its value.
        if matches!(base, Expr::LocalGet(_))
            && !dec.is_factory
            && decorators[index + 1..].iter().any(|later| later.is_factory)
        {
            let value_id = ctx.fresh_local();
            out.push(Stmt::Let {
                lexical: false,
                byte_offset: 0, /*HPOS*/
                id: value_id,
                name: format!("__perry_dec_{value_id}"),
                ty: Type::Any,
                mutable: false,
                init: Some(base),
            });
            callees.push((Expr::LocalGet(value_id), dec.name.clone(), dec.byte_offset));
            continue;
        }
        if dec.is_factory {
            let temp_id = ctx.fresh_local();
            out.push(Stmt::Let {
                lexical: false,
                byte_offset: 0, /*HPOS*/
                id: temp_id,
                name: format!("__perry_dec_{}", temp_id),
                ty: Type::Function(FunctionType {
                    params: Vec::new(),
                    return_type: Box::new(Type::Any),
                    is_async: false,
                    is_generator: false,
                }),
                mutable: false,
                init: Some(Expr::Call {
                    byte_end: 0,
                    callee: Box::new(base),
                    args: dec.args.clone(),
                    type_args: Vec::new(),
                    byte_offset: dec.byte_offset,
                    callee_text: None,
                }),
            });
            callees.push((Expr::LocalGet(temp_id), dec.name.clone(), dec.byte_offset));
        } else {
            callees.push((base, dec.name.clone(), dec.byte_offset));
        }
    }

    for (callee, dec_name, dec_offset) in callees.into_iter().rev() {
        let call = Expr::Call {
            byte_end: 0,
            callee: Box::new(callee),
            args: invocation_args.clone(),
            type_args: Vec::new(),
            byte_offset: dec_offset,
            callee_text: None,
        };
        match class_name_for_replacement_check {
            Some(class_name) => {
                let ret_id = ctx.fresh_local();
                out.push(Stmt::Let {
                    lexical: false,
                    byte_offset: 0, /*HPOS*/
                    id: ret_id,
                    name: format!("__perry_dec_ret_{}", ret_id),
                    ty: Type::Any,
                    mutable: false,
                    init: Some(call),
                });
                let msg = format!(
                    "Class decorator `@{dec_name}` on `{class_name}` returned a value. \
Perry does not install decorator return values as class replacements (see \
docs/src/language/decorators.md). Return `undefined` (or nothing) to keep \
the decorator running for side effects only."
                );
                // Issue #832: also accept the identity return (`return target`)
                // as a no-op — node under `--experimental-strip-types` ignores
                // decorator return values entirely, and many real-world
                // decorators (factory output that hasn't been simplified, the
                // trivial `return target` no-op) hit this. Only the *actual*
                // class-replacement case (`return SomeOtherFn`) still throws.
                // The target is the first invocation arg (`Expr::ClassRef` for
                // class decorators); if it's not available, fall back to the
                // original strict undefined-only check.
                let ret_get = Expr::LocalGet(ret_id);
                let ne_undef = Expr::Compare {
                    byte_offset: dec_offset,
                    op: CompareOp::Ne,
                    left: Box::new(ret_get.clone()),
                    right: Box::new(Expr::Undefined),
                };
                let condition = match invocation_args.first() {
                    Some(target_expr) => Expr::Logical {
                        byte_offset: dec_offset,
                        op: LogicalOp::And,
                        left: Box::new(ne_undef),
                        right: Box::new(Expr::Compare {
                            byte_offset: dec_offset,
                            op: CompareOp::Ne,
                            left: Box::new(ret_get),
                            right: Box::new(target_expr.clone()),
                        }),
                    },
                    None => ne_undef,
                };
                out.push(Stmt::If {
                    condition,
                    // Perry has dedicated HIR variants for built-in errors
                    // (`Expr::TypeErrorNew`, etc.); the generic
                    // `Expr::New { class_name: "TypeError" }` path falls
                    // through to an empty-object placeholder and prints
                    // `Uncaught exception: [object] (bits=…)`.
                    then_branch: vec![Stmt::Throw(Expr::TypeErrorNew(
                        Box::new(Expr::String(msg)),
                        dec_offset,
                    ))],
                    else_branch: None,
                });
            }
            None => {
                out.push(Stmt::Expr(call));
            }
        }
    }
}

fn append_reflect_metadata_decorator(
    out: &mut Vec<Stmt>,
    dec: &Decorator,
    invocation_args: &[Expr],
) {
    let key = dec.args.first().cloned().unwrap_or(Expr::Undefined);
    let value = dec.args.get(1).cloned().unwrap_or(Expr::Undefined);
    let target = invocation_args.first().cloned().unwrap_or(Expr::Undefined);
    let property_key = invocation_args.get(1).cloned().and_then(|arg| {
        if matches!(arg, Expr::Undefined) {
            None
        } else {
            Some(Box::new(arg))
        }
    });
    out.push(Stmt::Expr(Expr::ReflectDefineMetadata {
        key: Box::new(key),
        value: Box::new(value),
        target: Box::new(target),
        property_key,
    }));
}

/// Read a built-in constructor through `globalThis`, producing the same
/// first-class function value as a bare built-in identifier.
fn builtin_metadata_constructor(name: &str) -> Expr {
    Expr::PropertyGet {
        byte_end: 0,
        object: Box::new(Expr::GlobalGet(0)),
        property: name.to_string(),
        byte_offset: 0,
    }
}

/// Convert a lowered TypeScript type into its legacy `design:*` metadata
/// value, following TypeScript's `emitDecoratorMetadata` constructor mapping.
fn type_metadata_expr(ty: &Type) -> Expr {
    match ty {
        Type::Named(name) => Expr::ClassRef(name.clone()),
        Type::Generic { base, .. } => Expr::ClassRef(base.clone()),
        Type::Array(_) | Type::Tuple(_) => builtin_metadata_constructor("Array"),
        Type::String | Type::StringLiteral(_) => builtin_metadata_constructor("String"),
        Type::Number | Type::Int32 => builtin_metadata_constructor("Number"),
        Type::Boolean => builtin_metadata_constructor("Boolean"),
        Type::BigInt => builtin_metadata_constructor("BigInt"),
        Type::Symbol => builtin_metadata_constructor("Symbol"),
        Type::Promise(_) => builtin_metadata_constructor("Promise"),
        Type::Object(_) | Type::Union(_) | Type::Any | Type::Unknown => {
            builtin_metadata_constructor("Object")
        }
        Type::Function(_) => builtin_metadata_constructor("Function"),
        _ => Expr::Undefined,
    }
}

fn decorator_callee_expr(ctx: &LoweringContext, name: &str) -> Expr {
    if let Some(id) = ctx.lookup_func(name) {
        Expr::FuncRef(id)
    } else if let Some(orig_name) = ctx.lookup_imported_func(name) {
        let (param_types, return_type) = ctx
            .lookup_extern_func_types(orig_name)
            .map(|(p, r)| (p.clone(), r.clone()))
            .unwrap_or_else(|| (Vec::new(), Type::Any));
        Expr::ExternFuncRef {
            name: orig_name.to_string(),
            param_types,
            return_type,
        }
    } else if let Some(id) = ctx.lookup_local(name) {
        Expr::LocalGet(id)
    } else {
        Expr::ExternFuncRef {
            name: name.to_string(),
            param_types: Vec::new(),
            return_type: Type::Any,
        }
    }
}

const REFLECT_METADATA_INSTALL: &str = "js_reflect_install_metadata";

fn is_reflect_metadata_install(stmt: &Stmt) -> bool {
    matches!(stmt, Stmt::Expr(Expr::Call { callee, .. })
        if matches!(callee.as_ref(), Expr::ExternFuncRef { name, .. } if name == REFLECT_METADATA_INSTALL))
}

/// True when `module` imports `reflect-metadata` (or the program pass already
/// gave it the install).
pub fn installs_reflect_metadata(module: &Module) -> bool {
    module.init.iter().any(is_reflect_metadata_install)
}

/// The package patches the realm's Reflect, which a dependency can read while
/// it loads, before the importing module's body. Every module of a program
/// that imports it therefore starts with the install; the runtime makes the
/// repeats no-ops. Classes already lowered keep `decl_stmt` on their statement.
pub fn prepend_reflect_metadata_install(module: &mut Module) {
    if installs_reflect_metadata(module) {
        return;
    }
    module.init.insert(
        0,
        Stmt::Expr(Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::ExternFuncRef {
                name: REFLECT_METADATA_INSTALL.into(),
                param_types: vec![Type::Any],
                return_type: Type::Any,
            }),
            args: vec![builtin_metadata_constructor("Reflect")],
            type_args: Vec::new(),
            byte_offset: 0,
            callee_text: None,
        }),
    );
    for class in &mut module.classes {
        if let Some(stmt) = class.decl_stmt.as_mut() {
            *stmt += 1;
        }
    }
}

pub(crate) fn install_reflect_metadata_shim(module: &mut Module) {
    prepend_reflect_metadata_install(module);
    use std::sync::atomic::{AtomicBool, Ordering};
    static EMITTED: AtomicBool = AtomicBool::new(false);
    if EMITTED.swap(true, Ordering::Relaxed) {
        return;
    }
    eprintln!(
        "[perry] note: `import \"reflect-metadata\"` is satisfied by Perry's built-in \
metadata subset. Implemented surface: Reflect.defineMetadata, getMetadata, \
getOwnMetadata, hasMetadata, hasOwnMetadata, getMetadataKeys, \
getOwnMetadataKeys, deleteMetadata, and @Reflect.metadata(...). \
Anything outside this surface (Symbol-keyed metadata, the full reflect-metadata \
runtime used by class-validator/TypeORM) is not provided. \
See docs/src/language/decorators.md."
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `@dec @make(dec = other)` calls the `dec` of before the assignment.
    #[test]
    fn a_bare_decorator_keeps_its_value_while_later_ones_are_evaluated() {
        let evaluated = |decorators: &str| -> Vec<String> {
            let source = format!(
                "let dec: any = (t: any) => {{}}; const other = dec;
const make = (x: any) => (t: any) => {{}};
{decorators} class A {{}}"
            );
            let ast = perry_parser::parse_typescript(&source, "dec.ts").unwrap();
            let module = crate::lower::lower_module(&ast, "dec", "dec.ts").unwrap();
            module
                .init
                .iter()
                .filter_map(|stmt| match stmt {
                    Stmt::Let {
                        name,
                        init: Some(init),
                        ..
                    } if name.starts_with("__perry_dec_") && !name.contains("ret") => {
                        Some(if matches!(init, Expr::LocalGet(_)) {
                            "value".to_string()
                        } else {
                            "factory".to_string()
                        })
                    }
                    _ => None,
                })
                .collect()
        };
        assert_eq!(evaluated("@dec @make(dec = other)"), ["value", "factory"]);
        assert_eq!(evaluated("@make(dec = other) @dec"), ["factory"]);
        assert!(evaluated("@dec").is_empty());
    }
}
