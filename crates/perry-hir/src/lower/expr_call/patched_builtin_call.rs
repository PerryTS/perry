//! #10848: direct calls to a built-in member the program replaces.
//!
//! `console.log(…)`, `Math.max(…)`, `JSON.stringify(…)` normally devirtualize
//! to their intrinsic implementation. When the whole-program pre-scan
//! (`crate::patched_builtins`) saw that member being written anywhere, the
//! intrinsic is no longer known to be what the property holds, so the call is
//! lowered as an ordinary dynamic method call: read the property off the live
//! receiver object and invoke it with that receiver as `this`. This runs
//! BEFORE every intrinsic dispatch arm, so none of them can bind the call.
//!
//! #12643: when only dynamic code (a non-constant `eval`/`new Function`
//! reaching the global scope) may replace it, the call is lowered as usual
//! and guarded: `NamespacePatched(ns) ? <the dynamic call> : <the intrinsic>`.
//! The test reads the shadow bit of the namespace's member holder, which the
//! runtime sets on any write to the holder and on any change of the
//! `globalThis[ns]` binding, before the callee would have been read; each arm
//! then evaluates the arguments once, in order.

use anyhow::Result;
use swc_common::Spanned;
use swc_ecma_ast as ast;

use crate::ir::*;
use crate::patched_builtins::{
    is_builtin_namespace, namespace_call_guarded, namespace_member_patched, static_member_name,
};

use super::super::LoweringContext;
use super::unwrap_call_callee_ts_wrappers;

/// An identifier that still names the global built-in (no local, function,
/// class or import binding shadows it).
fn is_unshadowed_global(ctx: &LoweringContext, name: &str) -> bool {
    !ctx.shadows_unqualified_global(name)
}

/// `N` / `globalThis.N` for an unshadowed builtin namespace `N`.
fn namespace_receiver_name(ctx: &LoweringContext, obj: &ast::Expr) -> Option<String> {
    match unwrap_call_callee_ts_wrappers(obj) {
        ast::Expr::Ident(id) => {
            let name = id.sym.as_ref();
            (is_builtin_namespace(name) && is_unshadowed_global(ctx, name))
                .then(|| name.to_string())
        }
        ast::Expr::Member(m) => {
            let ast::Expr::Ident(root) = unwrap_call_callee_ts_wrappers(&m.obj) else {
                return None;
            };
            let root = root.sym.as_ref();
            if !matches!(root, "globalThis" | "global") || !is_unshadowed_global(ctx, root) {
                return None;
            }
            static_member_name(&m.prop).filter(|n| is_builtin_namespace(n))
        }
        _ => None,
    }
}

/// What [`try_patched_builtin_call`] decided.
pub(super) enum NamespaceCall {
    /// Not a builtin namespace call, or nothing can replace its member.
    Plain(Vec<Expr>),
    /// The member is replaced by program code: the dynamic call.
    Dynamic(Expr),
    /// Dynamic code may replace the member or the binding: lower the call as
    /// usual, then [`NamespaceGuard::wrap`] it.
    Guarded(Vec<Expr>, NamespaceGuard),
}

/// The generic arm of a guarded namespace call.
pub(super) struct NamespaceGuard {
    ns: String,
    generic: Expr,
}

impl NamespaceGuard {
    /// `NamespacePatched(ns) ? generic : fast`.
    pub(super) fn wrap(self, fast: Expr) -> Expr {
        Expr::Conditional {
            byte_offset: 0, /*HPOS*/
            condition: Box::new(Expr::NamespacePatched(self.ns)),
            then_expr: Box::new(self.generic),
            else_expr: Box::new(fast),
        }
    }
}

/// The live namespace object off the global object — the same object a
/// patching write stores into (and the replacement after
/// `globalThis.console = {…}`). Read through the real global object, not the
/// `GlobalGet(0)` sentinel: codegen recognizes `GlobalGet(0).Promise.resolve(…)`
/// as the intrinsic again and would bind the call straight back to it. The
/// read stands at the namespace name it reads (`byte_offset`).
fn live_namespace(ns: &str, byte_offset: u32) -> Expr {
    Expr::PropertyGet {
        byte_end: 0,
        byte_offset,
        object: Box::new(Expr::GlobalThisExpr),
        property: ns.to_string(),
    }
}

/// Can the lowered arguments appear in both arms of the guard? Each arm runs
/// alone, so nothing is evaluated twice; but a definition (a closure or class
/// body, with its function id) or a suspension point must exist once.
pub(super) fn duplicable(args: &[Expr]) -> bool {
    fn ok(e: &Expr) -> bool {
        if matches!(
            e,
            Expr::Closure { .. }
                | Expr::ClassExprFresh { .. }
                | Expr::ClassIsFirstEvaluation { .. }
                | Expr::RegisterClassParentDynamic { .. }
                | Expr::RegisterClassCaptures { .. }
                | Expr::RefreshClassExprCaptures { .. }
                | Expr::RegisterClassStaticSymbol { .. }
                | Expr::RegisterClassComputedMethod { .. }
                | Expr::RegisterClassComputedAccessor { .. }
                | Expr::ClassEnvStamp { .. }
                | Expr::ClassStaticSymbolSet { .. }
                | Expr::ScopedTemp { .. }
                | Expr::Await(..)
                | Expr::Yield { .. }
        ) {
            return false;
        }
        let mut all = true;
        crate::walker::walk_expr_children(e, &mut |c| all &= ok(c));
        all
    }
    args.iter().all(ok)
}

pub(super) fn try_patched_builtin_call(
    ctx: &LoweringContext,
    call: &ast::CallExpr,
    args: Vec<Expr>,
) -> Result<NamespaceCall> {
    let ast::Callee::Expr(callee) = &call.callee else {
        return Ok(NamespaceCall::Plain(args));
    };
    let ast::Expr::Member(member) = unwrap_call_callee_ts_wrappers(callee) else {
        return Ok(NamespaceCall::Plain(args));
    };
    let Some(method) = static_member_name(&member.prop) else {
        return Ok(NamespaceCall::Plain(args));
    };
    let Some(ns) = namespace_receiver_name(ctx, &member.obj) else {
        return Ok(NamespaceCall::Plain(args));
    };
    if namespace_member_patched(&ns, &method) {
        let object = live_namespace(&ns, member.obj.span().lo.0);
        return Ok(NamespaceCall::Dynamic(dynamic_member_call(
            call, member, object, method, args,
        )));
    }
    if !namespace_call_guarded() {
        return Ok(NamespaceCall::Plain(args));
    }
    if !duplicable(&args) {
        // A definition in the arguments cannot sit in both arms. A pair made
        // only for the facts lowering stays the call it was (MATHC1), unless
        // the namespace is handed on as a value: a store through that value
        // may replace the member, and with no pair no verdict stands here.
        if !crate::patched_builtins::namespace_call_guarded_by_scan()
            && !crate::patched_builtins::namespace_member_replaceable(&ns, &method)
        {
            return Ok(NamespaceCall::Plain(args));
        }
        // A definition in the arguments: the one dynamic call.
        let object = live_namespace(&ns, member.obj.span().lo.0);
        return Ok(NamespaceCall::Dynamic(dynamic_member_call(
            call, member, object, method, args,
        )));
    }
    let generic = dynamic_member_call(
        call,
        member,
        live_namespace(&ns, member.obj.span().lo.0),
        method,
        args.clone(),
    );
    Ok(NamespaceCall::Guarded(args, NamespaceGuard { ns, generic }))
}

/// `object.method(args…)` as an ordinary property-get-then-call: the callee is
/// read off the live receiver and invoked with it as `this`, carrying `call`'s
/// spread arguments. The member read stands at `member`'s token (the callee
/// member of `call`, as the plain member call's read), the call at `call`.
pub(super) fn dynamic_member_call(
    call: &ast::CallExpr,
    member: &ast::MemberExpr,
    object: Expr,
    method: String,
    args: Vec<Expr>,
) -> Expr {
    let callee = Box::new(Expr::PropertyGet {
        byte_end: 0,
        byte_offset: crate::lower::member_token(member),
        object: Box::new(object),
        property: method,
    });
    if call.args.iter().any(|a| a.spread.is_some()) {
        let args = call
            .args
            .iter()
            .zip(args)
            .map(|(ast_arg, lowered)| {
                if ast_arg.spread.is_some() {
                    CallArg::Spread(lowered)
                } else {
                    CallArg::Expr(lowered)
                }
            })
            .collect();
        return Expr::CallSpread {
            byte_offset: crate::lower::call_token(call),
            byte_end: 0,
            callee,
            args,
            type_args: Vec::new(),
            callee_text: None,
        };
    }
    Expr::Call {
        byte_end: 0,
        callee,
        args,
        type_args: Vec::new(),
        byte_offset: crate::lower::call_token(call),
        callee_text: None,
    }
}

/// STATICWRITE1: a name that still reads the global binding: no local,
/// function, class, import or native-module binding shadows it.
fn reads_global_binding(ctx: &LoweringContext, name: &str) -> bool {
    !ctx.shadows_unqualified_global(name) && ctx.lookup_native_module(name).is_none()
}

/// The member a call names on a global or imported holder: `X.m(..)`,
/// `X.y.m(..)`, `globalThis.X.m(..)`, `globalThis.n(..)`, or a bare `n(..)`.
/// Whether the call is direct is asked of its lowering ([`reads_member`]).
pub(super) fn named_builtin_call(
    ctx: &LoweringContext,
    call: &ast::CallExpr,
) -> Option<crate::patched_builtins::DirectCall> {
    let ast::Callee::Expr(callee) = &call.callee else {
        return None;
    };
    let global = |name: &str| reads_global_binding(ctx, name);
    let is_global_object = |e: &ast::Expr| {
        matches!(unwrap_call_callee_ts_wrappers(e), ast::Expr::Ident(id)
            if matches!(id.sym.as_ref(), "globalThis" | "global") && global(id.sym.as_ref()))
    };
    let of = |holder: Option<String>, member: String, imported: bool| {
        Some(crate::patched_builtins::DirectCall {
            holder,
            member,
            imported,
        })
    };
    let member = match unwrap_call_callee_ts_wrappers(callee) {
        ast::Expr::Ident(id) if global(id.sym.as_ref()) => {
            return of(None, id.sym.to_string(), false)
        }
        ast::Expr::Member(member) => member,
        _ => return None,
    };
    let method = static_member_name(&member.prop)?;
    match unwrap_call_callee_ts_wrappers(&member.obj) {
        e if is_global_object(e) => of(None, method, false),
        ast::Expr::Ident(id) if global(id.sym.as_ref()) => {
            of(Some(id.sym.to_string()), method, false)
        }
        // `import { Buffer } from "node:buffer"`.
        ast::Expr::Ident(id) => match ctx.lookup_native_module(id.sym.as_ref())? {
            (_, Some(export)) => of(Some(export.to_string()), method, true),
            _ => None,
        },
        ast::Expr::Member(g) => {
            let name = static_member_name(&g.prop)?;
            match unwrap_call_callee_ts_wrappers(&g.obj) {
                e if is_global_object(e) => of(Some(name), method, false),
                ast::Expr::Ident(id) if global(id.sym.as_ref()) => {
                    of(Some(format!("{}.{name}", id.sym)), method, false)
                }
                // `buffer.Buffer.from(..)` on a module namespace.
                ast::Expr::Ident(id) => match ctx.lookup_native_module(id.sym.as_ref())? {
                    (_, None) => of(Some(name), method, true),
                    _ => None,
                },
                _ => None,
            }
        }
        _ => None,
    }
}

/// Does `lowered`, the lowering of a call that names `call`, read the member
/// off its live holder? It is then still a call of that property (or of the
/// global binding), or is guarded by the holder's shadow bit; every other form
/// is an operation the compiler chose by the name. `passed`: the number of
/// arguments in the source.
pub(super) fn reads_member(
    lowered: &Expr,
    call: &crate::patched_builtins::DirectCall,
    passed: usize,
) -> bool {
    let (callee, args) = match lowered {
        // The arm the pair takes is noted when it is picked (`namespace_pairs`).
        Expr::Conditional { condition, .. } => {
            return matches!(**condition, Expr::NamespacePatched(_))
        }
        Expr::Call { callee, args, .. } => (&**callee, args.len()),
        Expr::CallSpread { callee, args, .. } => (&**callee, args.len()),
        _ => return false,
    };
    // An argument became the receiver: `Buffer.compare(a, b)` as the method
    // call `a.compare(b)`, which reads no static.
    if args < passed {
        return false;
    }
    match callee {
        Expr::PropertyGet {
            object, property, ..
        } if *property == call.member => match (&call.holder, &**object) {
            // The holder was dropped (`Buffer["from"](..)`): bound by the name.
            (Some(_), Expr::GlobalGet(0)) => false,
            // Codegen binds these by the holder's name too; a written call
            // reads the holder off `globalThis` (`live_namespace`).
            (Some(h), Expr::PropertyGet { object, .. })
                if matches!(**object, Expr::GlobalGet(0)) =>
            {
                !matches!(
                    (h.as_str(), property.as_str()),
                    (
                        "Promise",
                        "resolve"
                            | "reject"
                            | "all"
                            | "race"
                            | "allSettled"
                            | "any"
                            | "withResolvers"
                            | "try"
                    ) | ("Array", "fromAsync")
                )
            }
            (Some(_), _) => true,
            // Codegen binds the bare names of this set unless the program
            // rebinds them (DEC 255), except `fetch`, whose call stays a read
            // of the global's property.
            (None, Expr::GlobalGet(0)) => {
                property == "fetch"
                    || !crate::patched_builtins::is_global_function(property)
                    || crate::patched_builtins::global_function_patched(property)
            }
            (None, _) => true,
        },
        // `(0, n)(..)`, and a name read off the global object.
        Expr::Sequence(_) => true,
        Expr::Call { callee, .. } => matches!(&**callee, Expr::ExternFuncRef { name, .. }
            if name == "js_global_get_or_throw_unresolved"),
        _ => false,
    }
}

/// STATICWRITE1: `X.m(..)` on a free global holder that is not a #10848
/// namespace (a constructor's statics, `Buffer`, `URL`, ...), or a bare
/// `n(..)`, whose member or binding the program may have written
/// ([`crate::patched_builtins::static_member_written`],
/// [`crate::patched_builtins::global_binding_written`]): read the property
/// off the live holder and call the value, as node does. Every call the
/// program does not write keeps its direct native call. Runs before every
/// arm that binds such a call by its name.
pub(super) fn try_written_static_call(
    ctx: &mut LoweringContext,
    call: &ast::CallExpr,
) -> Result<Option<Expr>> {
    use crate::patched_builtins::{global_binding_written, static_member_written};
    let ast::Callee::Expr(callee) = &call.callee else {
        return Ok(None);
    };
    let global_object = |ctx: &LoweringContext, e: &ast::Expr| {
        matches!(unwrap_call_callee_ts_wrappers(e), ast::Expr::Ident(id)
            if matches!(id.sym.as_ref(), "globalThis" | "global")
                && reads_global_binding(ctx, id.sym.as_ref()))
    };
    let lower_args = |ctx: &mut LoweringContext| {
        call.args
            .iter()
            .map(|arg| super::lower_expr(ctx, &arg.expr))
            .collect::<Result<Vec<_>>>()
    };
    match unwrap_call_callee_ts_wrappers(callee) {
        ast::Expr::Member(member) => {
            let Some(method) = static_member_name(&member.prop) else {
                return Ok(None);
            };
            // `globalThis.n(..)`: the global binding `n`.
            if global_object(ctx, &member.obj) {
                if !global_binding_written(&method) {
                    return Ok(None);
                }
                report_written_builtin(&format!("globalThis.{method}"), None, &method);
                let args = lower_args(ctx)?;
                return Ok(Some(dynamic_member_call(
                    call,
                    member,
                    Expr::GlobalThisExpr,
                    method,
                    args,
                )));
            }
            let holder = match unwrap_call_callee_ts_wrappers(&member.obj) {
                ast::Expr::Ident(id) if reads_global_binding(ctx, id.sym.as_ref()) => {
                    id.sym.to_string()
                }
                ast::Expr::Member(g) if global_object(ctx, &g.obj) => {
                    let Some(name) = static_member_name(&g.prop) else {
                        return Ok(None);
                    };
                    name
                }
                _ => return Ok(None),
            };
            // A #10848 namespace keeps its own path (`try_patched_builtin_call`).
            if is_builtin_namespace(&holder) || !static_member_written(&holder, &method) {
                return Ok(None);
            }
            let bare = matches!(
                unwrap_call_callee_ts_wrappers(&member.obj),
                ast::Expr::Ident(_)
            );
            let object = super::lower_expr(ctx, &member.obj)?;
            let Some(object) = global_binding_read(object, bare) else {
                return Ok(None);
            };
            report_written_builtin(&format!("{holder}.{method}"), Some(&holder), &method);
            let args = lower_args(ctx)?;
            Ok(Some(dynamic_member_call(
                call, member, object, method, args,
            )))
        }
        ast::Expr::Ident(id) => {
            let name = id.sym.as_ref();
            // A store the timer/fetch rule names has its own path (DEC 255).
            if !reads_global_binding(ctx, name)
                || crate::patched_builtins::global_function_patched(name)
                || !global_binding_written(name)
            {
                return Ok(None);
            }
            let Some(value) = global_binding_read(super::lower_expr(ctx, callee)?, true) else {
                return Ok(None);
            };
            report_written_builtin(name, None, name);
            let args = lower_args(ctx)?;
            // `(0, n)(..)`: the binding's value, called with `this`
            // undefined like any unqualified call.
            let callee = Box::new(Expr::Sequence(vec![Expr::Number(0.0), value]));
            Ok(Some(plain_call(call, callee, args)))
        }
        _ => Ok(None),
    }
}

/// The lowered read of a name or `globalThis.X` when it reads the global
/// binding, as the live global object's property: a `GlobalGet(0).X` read is
/// re-read off the real global object, which codegen never binds back to an
/// intrinsic ([`live_namespace`]), or for a `bare` name off the global binding,
/// whose absence is a ReferenceError. A name that lowers to anything else
/// (`require`, `__dirname`, a constant) is not a global binding: `None`.
fn global_binding_read(lowered: Expr, bare: bool) -> Option<Expr> {
    match lowered {
        Expr::PropertyGet {
            object,
            property,
            byte_offset,
            ..
        } if matches!(*object, Expr::GlobalGet(0) | Expr::GlobalThisExpr) => Some(if bare {
            crate::lower::unresolved_global_get_expr(property, byte_offset)
        } else {
            live_namespace(&property, byte_offset)
        }),
        Expr::Call { ref callee, .. }
            if matches!(&**callee, Expr::ExternFuncRef { name, .. }
                if name == "js_global_get_or_throw_unresolved") =>
        {
            Some(lowered)
        }
        _ => None,
    }
}

/// `PERRY_STATIC_WRITE_REPORT=1`: one line per call STATICWRITE1 sends
/// through the written value.
pub(in crate::lower) fn report_written_builtin(what: &str, holder: Option<&str>, member: &str) {
    if std::env::var_os("PERRY_STATIC_WRITE_REPORT").is_some() {
        let why = crate::patched_builtins::static_write_reason(holder, member);
        eprintln!("static-write-call {what} {why}");
    }
}

/// `callee(args…)` carrying `call`'s spread arguments.
pub(super) fn plain_call(call: &ast::CallExpr, callee: Box<Expr>, args: Vec<Expr>) -> Expr {
    if call.args.iter().any(|a| a.spread.is_some()) {
        let args = call
            .args
            .iter()
            .zip(args)
            .map(|(ast_arg, lowered)| {
                if ast_arg.spread.is_some() {
                    CallArg::Spread(lowered)
                } else {
                    CallArg::Expr(lowered)
                }
            })
            .collect();
        return Expr::CallSpread {
            byte_offset: crate::lower::call_token(call),
            byte_end: 0,
            callee,
            args,
            type_args: Vec::new(),
            callee_text: None,
        };
    }
    Expr::Call {
        byte_end: 0,
        callee,
        args,
        type_args: Vec::new(),
        byte_offset: crate::lower::call_token(call),
        callee_text: None,
    }
}
