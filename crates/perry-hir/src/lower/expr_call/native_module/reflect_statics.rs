//! `Reflect` static-method calls.
//!
//! Extracted from `expr_call/native_module.rs` as a mechanical move; the
//! block runs in the same position it occupied inline, and `Ok(Err(args))`
//! means "not a `Reflect` static — keep checking the later receivers".

use super::*;

use anyhow::Result;
use swc_ecma_ast as ast;

/// The receiver of `Reflect.get` / `Reflect.set`: a bare `Expr::Undefined`
/// means that the call has no such argument and the target stands in, so a
/// literal `undefined` argument is written as `void undefined`.
fn receiver_operand(argument: Option<Expr>) -> Expr {
    match argument {
        Some(Expr::Undefined) => Expr::Void(Box::new(Expr::Undefined)),
        Some(receiver) => receiver,
        None => Expr::Undefined,
    }
}

pub(super) fn try_reflect_statics(
    ctx: &mut LoweringContext,
    call: &ast::CallExpr,
    member: &ast::MemberExpr,
    obj_name: &str,
    args: Vec<Expr>,
) -> Result<Result<Expr, Vec<Expr>>> {
    // A spread call declines: see `call_has_spread_arg`.
    if obj_name == "Reflect"
        && !ctx.shadows_unqualified_global("Reflect")
        && !super::super::call_has_spread_arg(call)
    {
        // #6677: accept the string-literal computed form too.
        if let Some(method_name) = super::super::static_call_prop_name(&member.prop) {
            match method_name {
                "get" => {
                    let mut it = args.into_iter();
                    let target = it.next().unwrap_or(Expr::Undefined);
                    let key = it.next().unwrap_or(Expr::Undefined);
                    // The optional `receiver` (3rd arg) is the `this` of an
                    // accessor.
                    let receiver = receiver_operand(it.next());
                    return Ok(Ok(Expr::ReflectGet {
                        target: Box::new(target),
                        key: Box::new(key),
                        receiver: Box::new(receiver),
                    }));
                }
                "set" => {
                    let mut it = args.into_iter();
                    let target = it.next().unwrap_or(Expr::Undefined);
                    let key = it.next().unwrap_or(Expr::Undefined);
                    let value = it.next().unwrap_or(Expr::Undefined);
                    let receiver = receiver_operand(it.next());
                    return Ok(Ok(Expr::ReflectSet {
                        target: Box::new(target),
                        key: Box::new(key),
                        value: Box::new(value),
                        receiver: Box::new(receiver),
                    }));
                }
                "has" => {
                    let mut it = args.into_iter();
                    let target = it.next().unwrap_or(Expr::Undefined);
                    let key = it.next().unwrap_or(Expr::Undefined);
                    return Ok(Ok(Expr::ReflectHas {
                        target: Box::new(target),
                        key: Box::new(key),
                    }));
                }
                "deleteProperty" => {
                    let mut it = args.into_iter();
                    let target = it.next().unwrap_or(Expr::Undefined);
                    let key = it.next().unwrap_or(Expr::Undefined);
                    return Ok(Ok(Expr::ReflectDelete {
                        target: Box::new(target),
                        key: Box::new(key),
                    }));
                }
                "ownKeys" => {
                    let target = args.into_iter().next().unwrap_or(Expr::Undefined);
                    return Ok(Ok(Expr::ReflectOwnKeys(Box::new(target))));
                }
                "apply" => {
                    let mut it = args.into_iter();
                    let func = it.next().unwrap_or(Expr::Undefined);
                    let this_arg = it.next().unwrap_or(Expr::Undefined);
                    // Spec sec-reflect.apply runs CreateListFromArrayLike
                    // on argumentsList, which throws a TypeError when
                    // Type(argumentsList) is not Object. An OMITTED
                    // argumentsList is `undefined` (not Object), so it
                    // must reach the runtime as `undefined` and throw —
                    // NOT default to an empty array, which would silently
                    // succeed with no args (test262
                    // Reflect/apply/arguments-list-is-not-array-like
                    // `Reflect.apply(fn, null /* empty */)`).
                    let args_arr = it.next().unwrap_or(Expr::Undefined);
                    return Ok(Ok(Expr::ReflectApply {
                        func: Box::new(func),
                        this_arg: Box::new(this_arg),
                        args: Box::new(args_arr),
                    }));
                }
                "construct" => {
                    // `Reflect.construct(C, [a, b])` of a class is `new C(a, b)`,
                    // lowered as that: the class value the name holds now, not
                    // the declaration. #2768: a `newTarget` has its own check
                    // and prototype, a spread no position, and a hole is the
                    // argument `undefined`; those take the runtime call.
                    if let [target, list] = call.args.as_slice() {
                        let class = matches!(target.expr.as_ref(), ast::Expr::Ident(name)
                            if ctx.lookup_class(name.sym.as_ref()).is_some());
                        let plain = match list.expr.as_ref() {
                            ast::Expr::Array(list) if class => list
                                .elems
                                .iter()
                                .map(|e| e.clone().filter(|e| e.spread.is_none()))
                                .collect::<Option<Vec<_>>>(),
                            _ => None,
                        };
                        if let Some(args) = plain {
                            let construct = ast::NewExpr {
                                span: call.span,
                                ctxt: call.ctxt,
                                callee: target.expr.clone(),
                                args: Some(args),
                                type_args: None,
                            };
                            return Ok(Ok(super::super::super::expr_new::lower_new(
                                ctx, &construct,
                            )?));
                        }
                    }
                    let mut it = args.into_iter();
                    let target = it.next().unwrap_or(Expr::Undefined);
                    let args_arr = it.next().unwrap_or(Expr::Array(vec![], None));
                    // 3rd arg = newTarget; defaults to `undefined` so the
                    // runtime falls back to the target/proxy itself.
                    let new_target = it.next().unwrap_or(Expr::Undefined);
                    return Ok(Ok(Expr::ReflectConstruct {
                        target: Box::new(target),
                        args: Box::new(args_arr),
                        new_target: Box::new(new_target),
                    }));
                }
                "defineProperty" => {
                    let mut it = args.into_iter();
                    let target = it.next().unwrap_or(Expr::Undefined);
                    let key = it.next().unwrap_or(Expr::Undefined);
                    let descriptor = it.next().unwrap_or(Expr::Undefined);
                    return Ok(Ok(Expr::ReflectDefineProperty {
                        target: Box::new(target),
                        key: Box::new(key),
                        descriptor: Box::new(descriptor),
                    }));
                }
                "getPrototypeOf" => {
                    let target = args.into_iter().next().unwrap_or(Expr::Undefined);
                    return Ok(Ok(Expr::ReflectGetPrototypeOf(Box::new(target))));
                }
                "getOwnPropertyDescriptor" => {
                    let mut it = args.into_iter();
                    let target = it.next().unwrap_or(Expr::Undefined);
                    let key = it.next().unwrap_or(Expr::Undefined);
                    return Ok(Ok(Expr::ReflectGetOwnPropertyDescriptor {
                        target: Box::new(target),
                        key: Box::new(key),
                    }));
                }
                "defineMetadata" => {
                    let (key, value, target, property_key) = take_reflect_kvtp_args(args);
                    return Ok(Ok(Expr::ReflectDefineMetadata {
                        key: Box::new(key),
                        value: Box::new(value),
                        target: Box::new(target),
                        property_key,
                    }));
                }
                "getMetadata" => {
                    let (key, target, property_key) = take_reflect_ktp_args(args);
                    return Ok(Ok(Expr::ReflectGetMetadata {
                        key: Box::new(key),
                        target: Box::new(target),
                        property_key,
                    }));
                }
                "getOwnMetadata" => {
                    let (key, target, property_key) = take_reflect_ktp_args(args);
                    return Ok(Ok(Expr::ReflectGetOwnMetadata {
                        key: Box::new(key),
                        target: Box::new(target),
                        property_key,
                    }));
                }
                "hasMetadata" => {
                    let (key, target, property_key) = take_reflect_ktp_args(args);
                    return Ok(Ok(Expr::ReflectHasMetadata {
                        key: Box::new(key),
                        target: Box::new(target),
                        property_key,
                    }));
                }
                "hasOwnMetadata" => {
                    let (key, target, property_key) = take_reflect_ktp_args(args);
                    return Ok(Ok(Expr::ReflectHasOwnMetadata {
                        key: Box::new(key),
                        target: Box::new(target),
                        property_key,
                    }));
                }
                "getMetadataKeys" => {
                    let (target, property_key) = take_reflect_tp_args(args);
                    return Ok(Ok(Expr::ReflectGetMetadataKeys {
                        target: Box::new(target),
                        property_key,
                    }));
                }
                "getOwnMetadataKeys" => {
                    let (target, property_key) = take_reflect_tp_args(args);
                    return Ok(Ok(Expr::ReflectGetOwnMetadataKeys {
                        target: Box::new(target),
                        property_key,
                    }));
                }
                "deleteMetadata" => {
                    let (key, target, property_key) = take_reflect_ktp_args(args);
                    return Ok(Ok(Expr::ReflectDeleteMetadata {
                        key: Box::new(key),
                        target: Box::new(target),
                        property_key,
                    }));
                }
                "setPrototypeOf" => {
                    // #2761: Reflect-specific — boolean result (false on
                    // rejected change) + TypeError on bad args, distinct
                    // from Object.setPrototypeOf (returns the object).
                    let mut it = args.into_iter();
                    let target = it.next().unwrap_or(Expr::Undefined);
                    let proto = it.next().unwrap_or(Expr::Undefined);
                    return Ok(Ok(Expr::ReflectSetPrototypeOf {
                        target: Box::new(target),
                        proto: Box::new(proto),
                    }));
                }
                "isExtensible" => {
                    // #2762: Reflect-specific semantics (boolean +
                    // TypeError on non-object), NOT Object.isExtensible.
                    let target = args.into_iter().next().unwrap_or(Expr::Undefined);
                    return Ok(Ok(Expr::ReflectIsExtensible(Box::new(target))));
                }
                "preventExtensions" => {
                    // #2762: Reflect-specific semantics (boolean +
                    // TypeError on non-object), NOT Object.preventExtensions.
                    let target = args.into_iter().next().unwrap_or(Expr::Undefined);
                    return Ok(Ok(Expr::ReflectPreventExtensions(Box::new(target))));
                }
                _ => {}
            }
        }
    }

    Ok(Err(args))
}
