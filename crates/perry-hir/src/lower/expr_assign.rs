//! Assignment expression lowering: `ast::Expr::Assign`.
//!
//! Tier 2.3 round 3 (v0.5.339) — extracts the 312-LOC `Assign` arm
//! from `lower_expr`. Covers `x = v`, `x += v` (and other compound
//! assigns), `obj.prop = v`, `obj[k] = v`, plus destructuring assigns
//! `[a, b] = arr` and `{a, b} = obj` (these last two desugar to a
//! sequence expression of individual assignments).

use crate::types::{LocalId, Type};
use anyhow::{Result, anyhow};
use swc_common::Spanned;
use swc_ecma_ast as ast;

use crate::ir::{BinaryOp, CompareOp, Expr, LogicalOp, Stmt, UnaryOp, WithSetFallback};
use crate::lower_patterns::{expr_ident_name, lower_assign_target_to_expr};

use super::{
    LoweringContext, lower_expr, lower_expr_assignment, strict_global_assign_existing_or_throw,
    with_set_fallback_for_ident,
};

fn assignment_target_inferred_name(target: &ast::AssignTarget) -> Option<String> {
    match target {
        ast::AssignTarget::Simple(ast::SimpleAssignTarget::Ident(ident)) => {
            let name = ident.id.sym.to_string();
            (!name.is_empty()).then_some(name)
        }
        _ => None,
    }
}

fn anonymous_class_without_own_static_name(class: &ast::ClassExpr) -> bool {
    if class.ident.is_some() {
        return false;
    }
    !class.class.body.iter().any(|member| match member {
        ast::ClassMember::Method(method) if method.is_static => {
            matches!(&method.key, ast::PropName::Ident(ident) if ident.sym.as_ref() == "name")
                || matches!(&method.key, ast::PropName::Str(s) if s.value.as_str() == Some("name"))
        }
        ast::ClassMember::ClassProp(prop) if prop.is_static => {
            matches!(&prop.key, ast::PropName::Ident(ident) if ident.sym.as_ref() == "name")
                || matches!(&prop.key, ast::PropName::Str(s) if s.value.as_str() == Some("name"))
        }
        _ => false,
    })
}

pub(crate) fn rhs_accepts_assignment_name(expr: &ast::Expr) -> bool {
    match expr {
        ast::Expr::Arrow(_) => true,
        ast::Expr::Fn(fn_expr) => fn_expr.ident.is_none(),
        ast::Expr::Class(class_expr) => anonymous_class_without_own_static_name(class_expr),
        ast::Expr::Paren(paren) => rhs_accepts_assignment_name(&paren.expr),
        _ => false,
    }
}

pub(crate) fn lower_rhs_with_assignment_name(
    ctx: &mut LoweringContext,
    rhs: &ast::Expr,
    name: Option<String>,
) -> Result<Expr> {
    let Some(name) = name.filter(|_| rhs_accepts_assignment_name(rhs)) else {
        return lower_expr(ctx, rhs);
    };
    let old_name = ctx.assignment_inferred_name.replace(name);
    let result = lower_expr(ctx, rhs);
    ctx.assignment_inferred_name = old_name;
    result
}

pub(crate) fn throw_type_error_const_assignment(name: &str, byte_offset: u32) -> Expr {
    Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::ExternFuncRef {
            name: "js_throw_type_error_const_assignment".to_string(),
            param_types: vec![Type::String],
            return_type: Type::Any,
        }),
        args: vec![Expr::String(name.to_string())],
        type_args: vec![],
        byte_offset,
        callee_text: None,
    }
}

fn throw_restricted_function_property_assignment(byte_offset: u32) -> Expr {
    Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::ExternFuncRef {
            name: "js_throw_restricted_function_property_assignment".to_string(),
            param_types: vec![],
            return_type: Type::Any,
        }),
        args: vec![],
        type_args: vec![],
        byte_offset,
        callee_text: None,
    }
}

pub(crate) fn throw_reference_error_unresolvable_assignment(name: &str, byte_offset: u32) -> Expr {
    Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::ExternFuncRef {
            name: "js_throw_reference_error_unresolvable_assignment".to_string(),
            param_types: vec![Type::String],
            return_type: Type::Any,
        }),
        args: vec![Expr::String(name.to_string())],
        type_args: vec![],
        byte_offset,
        callee_text: None,
    }
}

fn simple_ident_target_name(target: &ast::AssignTarget) -> Option<&str> {
    match target {
        ast::AssignTarget::Simple(ast::SimpleAssignTarget::Ident(ident)) => {
            Some(ident.id.sym.as_ref())
        }
        ast::AssignTarget::Simple(ast::SimpleAssignTarget::Paren(paren)) => {
            expr_ident_name(paren.expr.as_ref())
        }
        ast::AssignTarget::Simple(ast::SimpleAssignTarget::TsAs(ts_as)) => {
            expr_ident_name(ts_as.expr.as_ref())
        }
        ast::AssignTarget::Simple(ast::SimpleAssignTarget::TsNonNull(ts_nn)) => {
            expr_ident_name(ts_nn.expr.as_ref())
        }
        ast::AssignTarget::Simple(ast::SimpleAssignTarget::TsTypeAssertion(ts_ta)) => {
            expr_ident_name(ts_ta.expr.as_ref())
        }
        ast::AssignTarget::Simple(ast::SimpleAssignTarget::TsSatisfies(ts_sat)) => {
            expr_ident_name(ts_sat.expr.as_ref())
        }
        _ => None,
    }
}

fn logical_assignment_op(op: ast::AssignOp) -> Option<LogicalOp> {
    match op {
        ast::AssignOp::AndAssign => Some(LogicalOp::And),
        ast::AssignOp::OrAssign => Some(LogicalOp::Or),
        ast::AssignOp::NullishAssign => Some(LogicalOp::Coalesce),
        _ => None,
    }
}

fn lower_logical_assignment(
    ctx: &mut LoweringContext,
    assign: &ast::AssignExpr,
    rhs: Expr,
    op: LogicalOp,
) -> Result<Expr> {
    let left = Box::new(lower_assign_target_to_expr(ctx, &assign.left)?);
    let right = Box::new(lower_assignment_target(
        ctx,
        &assign.left,
        Box::new(rhs),
        assign.span.lo.0,
    )?);
    Ok(Expr::Logical {
        byte_offset: assign.span.lo.0,
        op,
        left,
        right,
    })
}

fn register_assignment_native_instance(
    ctx: &mut LoweringContext,
    var_name: String,
    module_name: String,
    class_name: String,
    register_scoped_fallback: bool,
) {
    if let Some(local_id) = ctx.lookup_local(&var_name) {
        ctx.register_local_id_native_instance(local_id, module_name, class_name);
        return;
    }

    // An unresolvable assignment target has no LocalId to key on. Preserve
    // the former name-keyed registrations for that global fallback path.
    if register_scoped_fallback {
        ctx.register_native_instance(var_name.clone(), module_name.clone(), class_name.clone());
    }
    ctx.push_module_native_instance((var_name, module_name, class_name));
}

pub(super) fn lower_assign(ctx: &mut LoweringContext, assign: &ast::AssignExpr) -> Result<Expr> {
    if let ast::AssignTarget::Simple(ast::SimpleAssignTarget::Ident(ident)) = &assign.left {
        if let Some(id) = ctx
            .native_completion_locals
            .get(ident.id.sym.as_ref())
            .copied()
        {
            anyhow::ensure!(
                assign.op == ast::AssignOp::Assign,
                "Invalid private completion update"
            );
            return Ok(Expr::LocalSet(
                id,
                Box::new(lower_expr(ctx, &assign.right)?),
            ));
        }
    }
    if let Some(target) = wrapped_super_target(&assign.left) {
        let mut plain = assign.clone();
        plain.left = ast::SimpleAssignTarget::SuperProp(target.clone()).into();
        return lower_assign(ctx, &plain);
    }
    if let Some(expr) = compound_super_assign(ctx, assign)? {
        return Ok(expr);
    }
    // #11797: a compound / logical member assignment used as a value
    // (`(levels[depth++] ??= new Set()).add(x)`) reaches here, not the
    // statement-level hoist below, and lowered its target twice.
    if let Some(expr) = compound_member_assign_once(ctx, assign)? {
        return Ok(expr);
    }
    // Detect assignments from native module calls and register for cross-function tracking.
    // e.g., `mongoClient = await MongoClient.connect(uri)` registers mongoClient as a mongodb instance.
    if assign.op == ast::AssignOp::Assign {
        if let ast::AssignTarget::Simple(ast::SimpleAssignTarget::Ident(target_ident)) =
            &assign.left
        {
            let var_name = target_ident.id.sym.to_string();
            // Unwrap await if present
            let inner_rhs = if let ast::Expr::Await(await_expr) = assign.right.as_ref() {
                await_expr.arg.as_ref()
            } else {
                assign.right.as_ref()
            };
            // Check for NativeModule.method() call (e.g., MongoClient.connect(uri))
            if let ast::Expr::Call(call_expr) = inner_rhs {
                // Few factories tag the variable: a call under a factory class
                // may not look at the receiver, and another branch may assign
                // an object of the program. Register before lowering the RHS so
                // its callbacks see the same LocalId-scoped identity as later
                // reads.
                let factory =
                    super::native_factory::factory_call_class(ctx, call_expr).filter(|result| {
                        matches!(*result, ("net", "Socket") | ("http", "ClientRequest"))
                    });
                if let Some((module_name, class_name)) = factory {
                    register_assignment_native_instance(
                        ctx,
                        var_name.clone(),
                        module_name.to_string(),
                        class_name.to_string(),
                        false,
                    );
                } else if let ast::Callee::Expr(callee) = &call_expr.callee {
                    if let ast::Expr::Member(member) = callee.as_ref() {
                        if let ast::Expr::Ident(obj_ident) = member.obj.as_ref() {
                            let obj_name = obj_ident.sym.as_ref();
                            if let Some((module_name, _)) = ctx.lookup_native_module(obj_name) {
                                if let ast::MemberProp::Ident(method_ident) = &member.prop {
                                    // A zero-argument call on a native handle
                                    // under the catch-all tag reads the method
                                    // instead of calling it. Of Node's own
                                    // modules only these give heap objects,
                                    // which do not depend on the tag. A
                                    // readline interface needs its own class.
                                    let class_name = match (module_name, method_ident.sym.as_ref())
                                    {
                                        ("pg", "connect") => Some("Client"),
                                        ("readline", "createInterface") => Some("Interface"),
                                        ("child_process" | "stream" | "vm", _) => Some("Instance"),
                                        (module, _)
                                            if crate::ir::is_node_builtin_module(module) =>
                                        {
                                            None
                                        }
                                        _ => Some("Instance"),
                                    };
                                    if let Some(class_name) = class_name {
                                        // #9847: tag the BINDING this assigns
                                        // to, not its spelling. The catch-all
                                        // arm above makes any method on any
                                        // native module tag the target, and
                                        // `push_module_native_instance` keyed
                                        // that on the identifier text for the
                                        // whole module — so one
                                        // `O = cp.spawn(...)` in a bundled
                                        // helper typed all 5,381 bindings named
                                        // `O` in claude-code's single-module
                                        // bundle as `child_process::Instance`,
                                        // including a `for (let {segment: O} of
                                        // …)` binding holding a grapheme
                                        // string. When the target resolves to a
                                        // local we key on its `LocalId`, which
                                        // keeps the cross-function reach the
                                        // module-wide table existed for (a
                                        // module-level `let client;` assigned
                                        // inside one function and read inside
                                        // another resolves to the same id in
                                        // both) without the homonym collision.
                                        // An unresolvable target — a bare
                                        // global with no binding — has no id to
                                        // key on and keeps the old name-keyed
                                        // registration; see the matching arm in
                                        // `lookup_native_instance`.
                                        register_assignment_native_instance(
                                            ctx,
                                            var_name.clone(),
                                            module_name.to_string(),
                                            class_name.to_string(),
                                            false,
                                        );
                                    }
                                }
                            }
                        }
                    }
                }
            }
            // Check for `new NativeClass(...)` assignment: `instance = new Database('mango.db')`.
            // Classified by the SAME helper the `let/const/var` initializer
            // path uses, so `let u; u = new C(...)` tags `u` exactly like
            // `const u = new C(...)` would. This arm used to keep its own,
            // looser copy that tagged every imported-native `new` — including
            // the heap-object `url` URL/URLSearchParams and `util`
            // TextEncoder/TextDecoder that the initializer path deliberately
            // excludes — so a later-assigned `import { URL } from "url"`
            // instance read `undefined` for every property (#11322).
            if let ast::Expr::New(new_expr) = inner_rhs {
                if let Some((module_name, class_name)) =
                    crate::destructuring::native_instance_for_new(ctx, new_expr)
                {
                    register_assignment_native_instance(
                        ctx,
                        var_name.clone(),
                        module_name,
                        class_name,
                        true,
                    );
                }
            }
            // Check for variable-to-variable assignment: `x = y` where y is a known native instance.
            // e.g., `mongoClient = client` where client was tracked from MongoClient.connect().
            if let ast::Expr::Ident(rhs_ident) = inner_rhs {
                let rhs_name = rhs_ident.sym.as_ref();
                let native_info = ctx
                    .lookup_native_instance(rhs_name)
                    .map(|(module, class)| (module.to_string(), class.to_string()));
                if let Some((module, class)) = native_info {
                    register_assignment_native_instance(ctx, var_name, module, class, false);
                }
            }
        }
    }

    if let Some(name) = simple_ident_target_name(&assign.left)
        .zip(expr_ident_name(assign.right.as_ref()))
        .and_then(|(left, right)| (left == right).then_some(left))
    {
        // `x = x` with no binding anywhere → ReferenceError (the RHS read of
        // an unresolvable reference throws before the sloppy-global create).
        // A pre-registered module `var` declared *later* in the source is
        // still a declared binding (var hoisting) — self-assignment before
        // the declaration statement is fine and yields undefined.
        if ctx.lookup_local(name).is_none() {
            return Ok(throw_reference_error_unresolvable_assignment(
                name,
                assign.span.lo.0,
            ));
        }
    }

    // NamedEvaluation also applies to logical assignment (`x ||= function(){}`,
    // `x &&= () => {}`, `x ??= class {}`): when the LHS is a plain identifier and
    // the RHS is an anonymous function/class, the function's `.name` becomes the
    // identifier (ES2024 §13.15.2). Plain compound assignments (`+=`, `*=`, …)
    // are NOT NamedEvaluation contexts, so they stay name-less.
    let inferred_name_op = matches!(
        assign.op,
        ast::AssignOp::Assign
            | ast::AssignOp::AndAssign
            | ast::AssignOp::OrAssign
            | ast::AssignOp::NullishAssign
    );
    let rhs = lower_rhs_with_assignment_name(
        ctx,
        &assign.right,
        inferred_name_op
            .then(|| assignment_target_inferred_name(&assign.left))
            .flatten(),
    )?;

    // #4586 / #4594: logical assignments (`&&=`, `||=`, `??=`) must not store
    // unconditionally. Desugaring to `a = (a OP rhs)` (the generic
    // compound-assign shape below) always runs PutValue, which for a property
    // target fires setters spuriously and throws `TypeError: Cannot assign to
    // read only property` on non-writable `Object.defineProperty` data props —
    // e.g. Zod v4's `inst._zod ??= {}` where `_zod` is already non-nullish and
    // read-only, breaking every check/refinement-based schema under
    // `perry.compilePackages`.
    //
    // Per ECMAScript LogicalAssignment, the store (PutValue) must be skipped
    // entirely when the short-circuit holds. `lower_logical_assignment`
    // desugars to `read(target) OP (target = rhs)` so the assignment lives on
    // the RHS of the logical operator and is therefore only evaluated on the
    // branch that actually needs to write. `rhs` is consumed exactly once.
    //
    // This covers both `Ident` and `Member` targets via the shared
    // `lower_assignment_target` helper: while plain `Ident` locals have no
    // setters, routing them through the short-circuit keeps the const-reassign
    // path spec-correct (the RHS is still evaluated before the
    // `TypeError: Assignment to constant variable` is thrown) and avoids a
    // dead, Member-only special case.
    if let Some(op) = logical_assignment_op(assign.op) {
        return lower_logical_assignment(ctx, assign, rhs, op);
    }

    // Handle compound assignment operators (+=, -=, *=, /=, etc.)
    let value = match assign.op {
        ast::AssignOp::Assign => Box::new(rhs),
        ast::AssignOp::AddAssign => {
            // a += b becomes a = a + b
            let left = Box::new(lower_assign_target_to_expr(ctx, &assign.left)?);
            Box::new(Expr::Binary {
                byte_offset: assign.span.lo.0,
                op: BinaryOp::Add,
                left,
                right: Box::new(rhs),
            })
        }
        ast::AssignOp::SubAssign => {
            let left = Box::new(lower_assign_target_to_expr(ctx, &assign.left)?);
            Box::new(Expr::Binary {
                byte_offset: assign.span.lo.0,
                op: BinaryOp::Sub,
                left,
                right: Box::new(rhs),
            })
        }
        ast::AssignOp::MulAssign => {
            let left = Box::new(lower_assign_target_to_expr(ctx, &assign.left)?);
            Box::new(Expr::Binary {
                byte_offset: assign.span.lo.0,
                op: BinaryOp::Mul,
                left,
                right: Box::new(rhs),
            })
        }
        ast::AssignOp::DivAssign => {
            let left = Box::new(lower_assign_target_to_expr(ctx, &assign.left)?);
            Box::new(Expr::Binary {
                byte_offset: assign.span.lo.0,
                op: BinaryOp::Div,
                left,
                right: Box::new(rhs),
            })
        }
        ast::AssignOp::ModAssign => {
            let left = Box::new(lower_assign_target_to_expr(ctx, &assign.left)?);
            Box::new(Expr::Binary {
                byte_offset: assign.span.lo.0,
                op: BinaryOp::Mod,
                left,
                right: Box::new(rhs),
            })
        }
        ast::AssignOp::BitAndAssign => {
            let left = Box::new(lower_assign_target_to_expr(ctx, &assign.left)?);
            Box::new(Expr::Binary {
                byte_offset: assign.span.lo.0,
                op: BinaryOp::BitAnd,
                left,
                right: Box::new(rhs),
            })
        }
        ast::AssignOp::BitOrAssign => {
            let left = Box::new(lower_assign_target_to_expr(ctx, &assign.left)?);
            Box::new(Expr::Binary {
                byte_offset: assign.span.lo.0,
                op: BinaryOp::BitOr,
                left,
                right: Box::new(rhs),
            })
        }
        ast::AssignOp::BitXorAssign => {
            let left = Box::new(lower_assign_target_to_expr(ctx, &assign.left)?);
            Box::new(Expr::Binary {
                byte_offset: assign.span.lo.0,
                op: BinaryOp::BitXor,
                left,
                right: Box::new(rhs),
            })
        }
        ast::AssignOp::LShiftAssign => {
            let left = Box::new(lower_assign_target_to_expr(ctx, &assign.left)?);
            Box::new(Expr::Binary {
                byte_offset: assign.span.lo.0,
                op: BinaryOp::Shl,
                left,
                right: Box::new(rhs),
            })
        }
        ast::AssignOp::RShiftAssign => {
            let left = Box::new(lower_assign_target_to_expr(ctx, &assign.left)?);
            Box::new(Expr::Binary {
                byte_offset: assign.span.lo.0,
                op: BinaryOp::Shr,
                left,
                right: Box::new(rhs),
            })
        }
        ast::AssignOp::ZeroFillRShiftAssign => {
            let left = Box::new(lower_assign_target_to_expr(ctx, &assign.left)?);
            Box::new(Expr::Binary {
                byte_offset: assign.span.lo.0,
                op: BinaryOp::UShr,
                left,
                right: Box::new(rhs),
            })
        }
        ast::AssignOp::ExpAssign => {
            // a **= b becomes a = a ** b
            let left = Box::new(lower_assign_target_to_expr(ctx, &assign.left)?);
            Box::new(Expr::Binary {
                byte_offset: assign.span.lo.0,
                op: BinaryOp::Pow,
                left,
                right: Box::new(rhs),
            })
        }
        ast::AssignOp::AndAssign | ast::AssignOp::OrAssign | ast::AssignOp::NullishAssign => {
            unreachable!("logical assignment is lowered before compound assignment")
        } // #853: the match above exhausts every `ast::AssignOp` variant
          // SWC ships today. If SWC adds a new operator, the build breaks
          // here — preferable to a silent runtime error path. No catch-all.
    };

    if matches!(assign.left, ast::AssignTarget::Pat(_)) {
        ctx.used_assignment_source =
            Some(crate::destructuring::AssignmentSource::of(&assign.right));
    }
    lower_assignment_target(ctx, &assign.left, value, assign.span.lo.0)
}

/// Lower `<name> = value` where `<name>` is an identifier assignment target.
///
/// #6300: this is the ONE place identifier stores are resolved, so the
/// `const`-immutability (and class-inner-name) checks can't be routed around.
/// It is shared by the bare-`Ident` `AssignTarget` arm below and by
/// `lower_expr_assignment`'s `Ident` arm, which is what the parenthesized /
/// TS-cast targets (`(c) = 9`, `(c as any) = 9`, `(c satisfies T) = 9`,
/// `(c!) = 9`) unwrap into. Before the extraction, only the bare-`Ident` arm
/// checked immutability, so any wrapper on the LHS silently mutated a `const`.
pub(crate) fn lower_ident_assignment(
    ctx: &mut LoweringContext,
    name: String,
    value: Box<Expr>,
    byte_offset: u32,
) -> Result<Expr> {
    if let Some(&id) = ctx.native_completion_locals.get(&name) {
        return Ok(Expr::LocalSet(id, value));
    }
    let with_envs = ctx.active_with_envs_for_ident(&name);
    if !with_envs.is_empty()
        && !ctx.current_strict
        && with_envs
            .iter()
            .all(|env| ctx.dynamic_eval_scopes.iter().any(|(id, _)| id == env))
        && ctx.lookup_local(&name).is_none()
        && ctx.lookup_class(&name).is_none()
        && !ctx.forward_class_shadows_local(&name)
        && ctx.lookup_func(&name).is_none()
    {
        // Only dynamic eval scopes (`lower::dynamic_eval`) can bind the
        // name: the nearest one that owns it takes the write, otherwise it is
        // a sloppy global, a property of the global object. The reference is
        // resolved before the value is evaluated, as in the spec.
        let global = Expr::PropertyGet {
            byte_end: 0,
            byte_offset,
            object: Box::new(Expr::GlobalGet(0)),
            property: "globalThis".to_string(),
        };
        let target = with_envs
            .iter()
            .rev()
            .fold(global, |outer, env| Expr::Conditional {
                byte_offset,
                condition: Box::new(Expr::ObjectHasOwn(
                    Box::new(Expr::LocalGet(*env)),
                    Box::new(Expr::String(name.clone())),
                )),
                then_expr: Box::new(Expr::LocalGet(*env)),
                else_expr: Box::new(outer),
            });
        return Ok(Expr::PropertySet {
            object: Box::new(target),
            property: name,
            value,
            byte_offset,
            byte_end: 0,
        });
    }
    if let Some((outermost, inner)) = with_envs.split_last() {
        let strict = ctx.current_strict;
        let written = ctx.fresh_local();
        let value_again = Expr::LocalGet(written);
        // The nearest object that has the name takes the write, and no object
        // outside it is asked. The write that falls to a variable is a plain
        // `LocalSet`: every pass that reasons about a variable from its writes
        // sees it.
        let (last, inner) = match with_set_fallback_for_ident(ctx, &name) {
            None => (
                sloppy_global_store(name.clone(), Box::new(value_again), byte_offset),
                &with_envs[..],
            ),
            Some(WithSetFallback::Local(id)) => {
                let stored = ctx.guard_store(id, &name, value_again, byte_offset);
                (Expr::LocalSet(id, Box::new(stored)), &with_envs[..])
            }
            Some(fallback) => {
                let set = Expr::WithSet {
                    object: Box::new(Expr::LocalGet(*outermost)),
                    property: name.clone(),
                    value: Box::new(value_again),
                    fallback,
                    strict,
                };
                (set, inner)
            }
        };
        let body = inner.iter().rev().fold(last, |outer, env| {
            let args = vec![
                Expr::LocalGet(*env),
                Expr::String(name.clone()),
                Expr::LocalGet(written),
                Expr::Bool(strict),
            ];
            Expr::Conditional {
                byte_offset,
                condition: Box::new(Expr::Call {
                    byte_end: 0,
                    callee: Box::new(Expr::ExternFuncRef {
                        name: "js_with_env_set".to_string(),
                        param_types: vec![Type::Any; args.len()],
                        return_type: Type::Any,
                    }),
                    args,
                    type_args: Vec::new(),
                    byte_offset,
                    callee_text: None,
                }),
                then_expr: Box::new(Expr::LocalGet(written)),
                else_expr: Box::new(outer),
            }
        });
        return Ok(Expr::ScopedTemp {
            id: written,
            value,
            body: Box::new(body),
        });
    }
    let targets_class_inner = ctx.resolve_class_inner_binding(&name).is_some();
    if targets_class_inner {
        Ok(Expr::Sequence(vec![
            *value,
            throw_type_error_const_assignment(&name, byte_offset),
        ]))
    } else if let Some(id) = ctx.lookup_local(&name) {
        if ctx.is_local_immutable(id) {
            // `const c = 1; c = 9` (and every wrapped spelling of the same
            // target) evaluates the RHS for side effects, then throws
            // `TypeError: Assignment to constant variable.` The read between
            // them is what the TDZ pass guards, so a `c` still uninitialized
            // throws its `ReferenceError` first, as SetMutableBinding does.
            return Ok(Expr::Sequence(vec![
                *value,
                Expr::LocalGet(id),
                throw_type_error_const_assignment(&name, byte_offset),
            ]));
        }
        // A JavaScript `var` inferred from an array literal can later hold an
        // ordinary object. Lowering is source-ordered, so revoke the local's
        // Array specialization as soon as a certainly non-array object is
        // assigned; subsequent `x.unshift(...)` / indexed reads must use
        // dynamic dispatch rather than ArrayHeader intrinsics. The module-wide
        // type-widening pass mirrors this decision onto the already-emitted
        // `Stmt::Let` declaration for codegen.
        let invalidate_array_type = matches!(
            ctx.lookup_local_type(&name),
            Some(Type::Array(_)) | Some(Type::Tuple(_))
        ) && assignment_is_certainly_non_array_object(&value);
        if invalidate_array_type {
            if let Some(ty) = ctx.locals.lookup_type_mut(&name) {
                *ty = Type::Any;
            }
        }
        let value = Box::new(ctx.guard_store(id, &name, *value, byte_offset));
        let local_set = Expr::LocalSet(id, value);
        let mirrors_script_var = super::lower_expr::global_script_this_enabled()
            && ctx.script_var_decl_names.contains(&name)
            && ctx.local_decl_scope_depth(&name) == Some(0);
        if mirrors_script_var {
            let global_this = Box::new(Expr::GlobalThisExpr);
            Ok(Expr::Sequence(vec![
                local_set,
                Expr::PutValueSet {
                    target: global_this.clone(),
                    key: Box::new(Expr::String(name)),
                    value: Box::new(Expr::LocalGet(id)),
                    receiver: global_this,
                    strict: ctx.current_strict,
                    element_offset: 0,
                    byte_offset: 0,
                    byte_end: 0,
                },
            ]))
        } else {
            Ok(local_set)
        }
    } else if ctx.lookup_class(&name).is_some() || ctx.forward_class_shadows_local(&name) {
        let class_name = ctx.resolve_class_name(&name);
        Ok(Expr::Call {
            byte_end: 0,
            callee: Box::new(Expr::ExternFuncRef {
                name: "js_class_lexical_binding_set".to_string(),
                param_types: vec![crate::types::Type::Any, crate::types::Type::Any],
                return_type: crate::types::Type::Any,
            }),
            args: vec![Expr::ClassRef(class_name), *value],
            type_args: Vec::new(),
            byte_offset: byte_offset,
            callee_text: None,
        })
    } else if ctx.lookup_func(&name).is_some() {
        // v0.5.757: don't shadow a class/function binding with an
        // implicit local for `<Name> = X` patterns. Drizzle's
        // sql.js uses `((sql2) => { ... })(sql || (sql = {}))`
        // (and the same for SQL) — since the binding exists
        // (truthy), the OR short-circuits and the assignment is
        // dead. Pre-fix the implicit local hid the original
        // binding from later reads. Just evaluate the RHS for
        // side effects. Refs #420.
        Ok(*value)
    } else {
        if ctx.current_strict {
            if matches!(name.as_str(), "undefined" | "NaN" | "Infinity") {
                return Ok(Expr::Sequence(vec![
                    *value,
                    throw_type_error_const_assignment(&name, byte_offset),
                ]));
            }
            // #5989: strict-mode assignment to an existing global
            // builtin is a property write, not a ReferenceError. See
            // `strict_global_assign_existing_or_throw` for the full
            // rationale.
            return Ok(strict_global_assign_existing_or_throw(name, value));
        }
        perry_parser::warn!(
            same: format!("undeclared variable {name}"),
            at: format!("{}:{}", ctx.source_file_path, byte_offset),
            "  Warning: Assignment to undeclared variable '{}', creating sloppy global",
            name
        );
        Ok(sloppy_global_store(name, value, byte_offset))
    }
}

/// The write of a sloppy implicit global. The binding IS a property of
/// globalThis (spec CreateGlobalVarBinding on the global object), so `foo = 1`
/// must be visible as `globalThis.foo`, write through to a pre-existing global
/// property, and observe a later `delete globalThis.foo`. Reads of the name
/// resolve through the `js_global_get_or_throw_unresolved` fallback, so no
/// module-local shadow may be created here (a stale local would keep serving
/// deleted/overwritten values).
///
/// `GlobalGet(0)` alone is a by-name routing SENTINEL in codegen (bare reads
/// lower to 0.0): the write must target the VALUE globalThis, which the
/// `PropertyGet { GlobalGet(0), "globalThis" }` shape resolves to the real
/// global object.
fn sloppy_global_store(name: String, value: Box<Expr>, byte_offset: u32) -> Expr {
    Expr::PropertySet {
        object: Box::new(Expr::PropertyGet {
            byte_end: 0,
            byte_offset,
            object: Box::new(Expr::GlobalGet(0)),
            property: "globalThis".to_string(),
        }),
        property: name,
        value,
        byte_offset,
        byte_end: 0,
    }
}

fn assignment_is_certainly_non_array_object(value: &Expr) -> bool {
    let value = crate::tdz_check::without_checks(value);
    matches!(
        value,
        Expr::This
            | Expr::Object(_)
            | Expr::ObjectSpread { .. }
            | Expr::ObjectAssign { .. }
            | Expr::Closure { .. }
            | Expr::Null
            | Expr::Undefined
    ) || matches!(value, Expr::New { class_name, .. } if class_name != "Array")
}

fn lower_assignment_target(
    ctx: &mut LoweringContext,
    target: &ast::AssignTarget,
    value: Box<Expr>,
    byte_offset: u32,
) -> Result<Expr> {
    match target {
        ast::AssignTarget::Simple(ast::SimpleAssignTarget::Ident(ident)) => {
            lower_ident_assignment(ctx, ident.id.sym.to_string(), value, byte_offset)
        }
        ast::AssignTarget::Simple(ast::SimpleAssignTarget::Member(member)) => {
            // A member store stands at its member token, as its read does.
            let byte_offset = crate::lower::member_token(member);
            // Proxy set: `proxy.foo = v` / `proxy[k] = v`
            if !matches!(member.prop, ast::MemberProp::PrivateName(_)) {
                if let ast::Expr::Ident(obj_ident) = member.obj.as_ref() {
                    let obj_name = obj_ident.sym.to_string();
                    if ctx.is_proxy_local(&obj_name) {
                        let proxy = Box::new(if let Some(id) = ctx.lookup_local(&obj_name) {
                            Expr::LocalGet(id)
                        } else {
                            lower_expr(ctx, &member.obj)?
                        });
                        let key = Box::new(match &member.prop {
                            ast::MemberProp::Ident(i) => Expr::String(i.sym.to_string()),
                            ast::MemberProp::Computed(c) => lower_expr(ctx, &c.expr)?,
                            ast::MemberProp::PrivateName(_) => unreachable!("guarded above"),
                        });
                        return Ok(Expr::PutValueSet {
                            target: proxy.clone(),
                            key,
                            value,
                            receiver: proxy,
                            strict: ctx.current_strict,
                            element_offset: member.span.lo.0,
                            byte_offset,
                            byte_end: 0,
                        });
                    }
                }
            }
            // Check if this is a static field assignment (e.g., Counter.count = 5)
            if let ast::Expr::Ident(obj_ident) = member.obj.as_ref() {
                let obj_name = obj_ident.sym.to_string();
                // Dynamic GeneratorFunction/AsyncGeneratorFunction results
                // use a compact non-closure runtime representation, but still
                // inherit Function.prototype's poisoned caller/arguments
                // accessors. The local's inferred brand is authoritative here.
                if let ast::MemberProp::Ident(prop_ident) = &member.prop {
                    let is_dynamic_generator = matches!(
                        ctx.lookup_local_type(&obj_name),
                        Some(Type::Named(name))
                            if matches!(name.as_str(), "GeneratorFunction" | "AsyncGeneratorFunction")
                    );
                    if is_dynamic_generator
                        && matches!(prop_ident.sym.as_ref(), "caller" | "arguments")
                    {
                        return Ok(Expr::Sequence(vec![
                            *value,
                            throw_restricted_function_property_assignment(byte_offset),
                        ]));
                    }
                }
                // `f.caller = v` / `f.arguments = v` on a declared function.
                // In strict code the rejected assignment throws directly. A
                // sloppy script must reach the runtime closure-receiver path,
                // where a non-strict ordinary function rejects with `false`
                // and PutValue keeps that failure silent. Refs test262
                // 13.2-*-s.
                if ctx.current_strict
                    && ctx.lookup_local(&obj_name).is_none()
                    && ctx.lookup_func(&obj_name).is_some()
                {
                    if let ast::MemberProp::Ident(prop_ident) = &member.prop {
                        if matches!(prop_ident.sym.as_ref(), "caller" | "arguments") {
                            return Ok(Expr::Sequence(vec![
                                *value,
                                throw_restricted_function_property_assignment(byte_offset),
                            ]));
                        }
                    }
                }
                // #5938 follow-up: resolve scope-local class renames so a
                // colliding body-local `class X`'s static write targets the
                // renamed registrant, not the first same-named one.
                let resolved_class = ctx.resolve_class_name(&obj_name);
                if ctx.lookup_class(&resolved_class).is_some()
                    && ctx.static_field_access_targets_template(&obj_name, &resolved_class)
                {
                    if let ast::MemberProp::Ident(prop_ident) = &member.prop {
                        let field_name = prop_ident.sym.to_string();
                        if ctx.has_static_field(&resolved_class, &field_name) {
                            return Ok(Expr::StaticFieldSet {
                                byte_offset,
                                class_name: resolved_class,
                                field_name,
                                value,
                            });
                        }
                    }
                }
                // #1350: process.exitCode = v. Route directly through
                // the runtime setter so the read side
                // (`process.exitCode` → `js_process_exit_code_get`)
                // sees the assigned value. The setter returns its
                // argument so the assignment expression yields the RHS,
                // matching JS semantics. Bypasses the generic
                // PropertySet → js_object_set_field_by_name path which
                // would silently drop the write — same shape as the
                // ProcessEnv assignment fix (#1344).
                if obj_name == "process" && ctx.lookup_local("process").is_none() {
                    if let ast::MemberProp::Ident(prop_ident) = &member.prop {
                        if prop_ident.sym.as_ref() == "exitCode" {
                            return Ok(Expr::Call {
                                byte_end: 0,
                                callee: Box::new(Expr::ExternFuncRef {
                                    name: "js_process_exit_code_set".to_string(),
                                    param_types: vec![crate::types::Type::Number],
                                    return_type: crate::types::Type::Number,
                                }),
                                args: vec![*value],
                                type_args: vec![],
                                byte_offset,
                                callee_text: None,
                            });
                        }
                    }
                }
            }

            // Issue #577 — `res.statusCode = 200` / `res.statusMessage = "OK"`
            // on a registered ServerResponse native instance. Rewrite to
            // a `__set_<name>` NativeMethodCall so codegen dispatches
            // through the http NATIVE_MODULE_TABLE entries.
            if let ast::Expr::Ident(obj_ident) = member.obj.as_ref() {
                let obj_name = obj_ident.sym.to_string();
                let native_instance = ctx
                    .lookup_native_instance(&obj_name)
                    .map(|(m, c)| (m.to_string(), c.to_string()));
                if let Some((module_name, class_name)) = native_instance {
                    if matches!(module_name.as_str(), "http" | "https") {
                        if let ast::MemberProp::Ident(prop_ident) = &member.prop {
                            let prop = prop_ident.sym.to_string();
                            let setter_method = match (class_name.as_str(), prop.as_str()) {
                                ("ServerResponse", "statusCode") => Some("__set_statusCode"),
                                ("ServerResponse", "statusMessage") => Some("__set_statusMessage"),
                                ("ServerResponse", "sendDate") => Some("__set_sendDate"),
                                ("ServerResponse", "strictContentLength") => {
                                    Some("__set_strictContentLength")
                                }
                                // #2154 — `http.Agent` / `https.Agent` tunable
                                // properties, which its native record keeps.
                                ("Agent", "protocol") => Some("__set_protocol"),
                                ("Agent", "maxSockets") => Some("__set_maxSockets"),
                                ("Agent", "maxFreeSockets") => Some("__set_maxFreeSockets"),
                                ("Agent", "maxTotalSockets") => Some("__set_maxTotalSockets"),
                                ("Agent", "keepAlive") => Some("__set_keepAlive"),
                                ("Agent", "keepAliveMsecs") => Some("__set_keepAliveMsecs"),
                                _ => None,
                            };
                            if let Some(method) = setter_method {
                                let object_expr = lower_expr(ctx, &member.obj)?;
                                return Ok(Expr::NativeMethodCall {
                                    byte_offset,
                                    module: module_name,
                                    class_name: Some(class_name),
                                    object: Some(Box::new(object_expr)),
                                    method: method.to_string(),
                                    args: vec![*value],
                                });
                            }
                        }
                    }
                }
            }

            // Issue #650: URL setters — `u.pathname = X` / `u.search = X` /
            // `u.hash = X` mutate the URL object's stored field AND re-derive
            // `href` so subsequent reads see the new composed string. Pre-fix
            // these fell through to generic PropertySet which only updated
            // the named field — `href` then stayed stale (the issue's exact
            // symptom: `u2.href` reads the original after `u2.pathname = "/x"`).
            if let ast::MemberProp::Ident(prop_ident) = &member.prop {
                let prop_name = prop_ident.sym.as_ref();
                let url_setter = matches!(
                    prop_name,
                    "pathname"
                        | "search"
                        | "hash"
                        | "protocol"
                        | "hostname"
                        | "port"
                        | "username"
                        | "password"
                        | "href"
                );
                if url_setter {
                    let is_url_recv = match member.obj.as_ref() {
                        // NH-NEW-BRAND: a host construction is no Perry URL.
                        ast::Expr::New(new_expr) => {
                            matches!(
                                new_expr.callee.as_ref(),
                                ast::Expr::Ident(ident) if ident.sym.as_ref() == "URL"
                                    && !ctx.shadows_unqualified_global("URL")
                            ) && !super::native_host_constructs(ctx, &new_expr.callee)
                                && !super::constructs_written_global(ctx, new_expr)
                        }
                        ast::Expr::Ident(ident) => {
                            ctx.local_is_builtin_instance(ident.sym.as_ref(), "URL")
                        }
                        _ => false,
                    };
                    if is_url_recv {
                        let url_expr = lower_expr(ctx, &member.obj)?;
                        return Ok(match prop_name {
                            "pathname" => Expr::UrlSetPathname {
                                url: Box::new(url_expr),
                                value,
                            },
                            "search" => Expr::UrlSetSearch {
                                url: Box::new(url_expr),
                                value,
                            },
                            "hash" => Expr::UrlSetHash {
                                url: Box::new(url_expr),
                                value,
                            },
                            "protocol" => Expr::UrlSetProtocol {
                                url: Box::new(url_expr),
                                value,
                            },
                            "hostname" => Expr::UrlSetHostname {
                                url: Box::new(url_expr),
                                value,
                            },
                            "port" => Expr::UrlSetPort {
                                url: Box::new(url_expr),
                                value,
                            },
                            "username" => Expr::UrlSetUsername {
                                url: Box::new(url_expr),
                                value,
                            },
                            "password" => Expr::UrlSetPassword {
                                url: Box::new(url_expr),
                                value,
                            },
                            "href" => Expr::UrlSetHref {
                                url: Box::new(url_expr),
                                value,
                            },
                            _ => unreachable!(),
                        });
                    }
                }
            }

            let object_expr = lower_expr(ctx, &member.obj)?;
            // #5437: `PutValueSet` / `PropertySet` carry the object expression
            // in BOTH `target` and `receiver`, and codegen evaluates both. When
            // the object is itself an assignment to a local — Next.js' React
            // renderer does `(r = n2(t = new nX(t, ...), ...)).parentFlushed =
            // !0` — duplicating it re-runs the assignment (and the nested `new
            // nX`), so the Request was constructed twice with the already-
            // reassigned `t` and its `resumableState` became another Request
            // (dynamic-SSR 500). Evaluate the assignment ONCE as a prelude and
            // read the just-assigned local back from both slots. Reusing the
            // assignment's own already-slotted local avoids a fresh temp (which
            // gets no codegen stack slot in expression position). Pure / non-
            // assignment objects keep the long-standing duplicate-in-place
            // shape so codegen fast paths and IR are unchanged.
            let reuse_id = if let Expr::LocalSet(set_id, _) = &object_expr {
                Some(*set_id)
            } else {
                None
            };
            let (mut prelude, object): (Option<Expr>, Box<Expr>) = match reuse_id {
                Some(id) => (Some(object_expr), Box::new(Expr::LocalGet(id))),
                None => (None, Box::new(object_expr.clone())),
            };
            match &member.prop {
                ast::MemberProp::Ident(ident) => {
                    let property = ident.sym.to_string();
                    // Ordinary property assignment, with function prototype
                    // metadata synchronized for dynamic class parents (#711).
                    if property == "prototype" {
                        return Ok(wrap_assign_object_prelude(
                            prelude.take(),
                            Expr::SetFunctionPrototype {
                                func: object,
                                proto: value,
                                strict: ctx.current_strict,
                            },
                        ));
                    }
                    // #1401: process.title = X — route through a runtime
                    // cell so subsequent reads see the new value. Without
                    // this, the assignment lands on the GlobalGet sentinel
                    // that the title getter never consults, so reads still
                    // return argv[0].
                    if property == "title" {
                        if let ast::Expr::Ident(obj_ident) = member.obj.as_ref() {
                            if obj_ident.sym.as_ref() == "process" {
                                return Ok(Expr::ProcessSetTitle(value));
                            }
                        }
                    }
                    Ok(wrap_assign_object_prelude(
                        prelude.take(),
                        Expr::PutValueSet {
                            target: object.clone(),
                            key: Box::new(Expr::String(property)),
                            value,
                            receiver: object,
                            strict: ctx.current_strict,
                            element_offset: member.span.lo.0,
                            byte_offset,
                            byte_end: 0,
                        },
                    ))
                }
                ast::MemberProp::Computed(computed) => {
                    let index = Box::new(lower_expr(ctx, &computed.expr)?);
                    // Specialize for Uint8Array/Buffer variables → byte-level access.
                    // See mirrored comment in IndexGet lowering: params
                    // typed `Buffer` must route through the byte-write path.
                    if let Expr::LocalGet(id) = &*object {
                        if let Some((_, _, ty)) = ctx.locals.iter().find(|(_, lid, _)| lid == id) {
                            // Numeric keys only — a STRING key stores an own
                            // property on the Buffer (Node's Buffer is an
                            // ordinary Uint8Array object), and an own key
                            // shadows the same-named prototype method. Folding
                            // it to the byte-write path silently dropped the
                            // store (see the mirrored comment in IndexGet).
                            let key_is_string = matches!(index.as_ref(), Expr::String(_))
                                || matches!(
                                    index.as_ref(),
                                    Expr::LocalGet(kid) if ctx
                                        .locals
                                        .iter()
                                        .find(|(_, lid, _)| lid == kid)
                                        .is_some_and(|(_, _, kty)| matches!(kty, Type::String))
                                );
                            if !key_is_string
                                && matches!(ty, Type::Named(n) if n == "Uint8Array" || n == "Buffer")
                            {
                                return Ok(wrap_assign_object_prelude(
                                    prelude.take(),
                                    Expr::Uint8ArraySet {
                                        array: object,
                                        index,
                                        value,
                                        element_offset: member.span.lo.0,
                                    },
                                ));
                            }
                        }
                    }
                    // Issue #529: mirror the IndexGet fold — `obj["key"] = v`
                    // with a static non-numeric string key is semantically a
                    // property assignment, not an indexed-element write.
                    // Numeric-string keys keep IndexSet so `arr["0"] = v`
                    // preserves spec-compliant element-write semantics.
                    if let Expr::String(key) = &*index {
                        let is_numeric_string = !key.is_empty()
                            && key.chars().all(|c| c.is_ascii_digit())
                            && !(key.len() > 1 && key.starts_with('0'));
                        if !is_numeric_string {
                            return Ok(wrap_assign_object_prelude(
                                prelude.take(),
                                Expr::PutValueSet {
                                    target: object.clone(),
                                    key: Box::new(Expr::String(key.clone())),
                                    value,
                                    receiver: object,
                                    strict: ctx.current_strict,
                                    element_offset: member.span.lo.0,
                                    byte_offset,
                                    byte_end: 0,
                                },
                            ));
                        }
                    }
                    Ok(wrap_assign_object_prelude(
                        prelude.take(),
                        Expr::PutValueSet {
                            target: object.clone(),
                            key: index,
                            value,
                            receiver: object,
                            strict: ctx.current_strict,
                            element_offset: member.span.lo.0,
                            byte_offset: 0,
                            byte_end: 0,
                        },
                    ))
                }
                ast::MemberProp::PrivateName(private) => {
                    // Private field assignment: this.#field = value. Guard the
                    // receiver so a write to a wrong receiver — or to a
                    // getter-only accessor / a private method — throws.
                    let private_name = format!("#{}", private.name);
                    let object = super::expr_member::wrap_private_guard(
                        ctx,
                        object,
                        &private_name,
                        super::expr_member::PRIV_OP_WRITE,
                    );
                    let property = super::expr_member::private_storage_property(ctx, &private_name);
                    Ok(wrap_assign_object_prelude(
                        prelude.take(),
                        Expr::PropertySet {
                            object,
                            property,
                            value,
                            byte_offset,
                            byte_end: 0,
                        },
                    ))
                }
            }
        }
        ast::AssignTarget::Simple(ast::SimpleAssignTarget::SuperProp(super_prop)) => {
            let key = match &super_prop.prop {
                ast::SuperProp::Ident(ident) => Box::new(Expr::String(ident.sym.to_string())),
                ast::SuperProp::Computed(computed) => Box::new(lower_expr(ctx, &computed.expr)?),
            };
            if let Some(home_id) = ctx.object_super_home_stack.last().copied() {
                Ok(Expr::ObjectSuperPropertySet {
                    home: Box::new(Expr::LocalGet(home_id)),
                    key,
                    value,
                    receiver: Box::new(Expr::This),
                })
            } else {
                let parent_class_name = ctx.current_class_super_ident.clone();
                let parent_class_id = parent_class_name
                    .as_deref()
                    .and_then(|parent| ctx.lookup_class(parent))
                    .unwrap_or(0);
                Ok(Expr::SuperPropertySet {
                    parent_class_id,
                    parent_class_name,
                    key,
                    value,
                })
            }
        }
        ast::AssignTarget::Pat(pat) => assignment_iife(ctx, pat, value),
        // Unwrap TypeScript type annotations and parentheses for assignment
        ast::AssignTarget::Simple(ast::SimpleAssignTarget::Paren(paren)) => {
            lower_expr_assignment(ctx, &paren.expr, value, byte_offset)
        }
        ast::AssignTarget::Simple(ast::SimpleAssignTarget::TsAs(ts_as)) => {
            lower_expr_assignment(ctx, &ts_as.expr, value, byte_offset)
        }
        ast::AssignTarget::Simple(ast::SimpleAssignTarget::TsNonNull(ts_nn)) => {
            lower_expr_assignment(ctx, &ts_nn.expr, value, byte_offset)
        }
        ast::AssignTarget::Simple(ast::SimpleAssignTarget::TsTypeAssertion(ts_ta)) => {
            lower_expr_assignment(ctx, &ts_ta.expr, value, byte_offset)
        }
        ast::AssignTarget::Simple(ast::SimpleAssignTarget::TsSatisfies(ts_sat)) => {
            lower_expr_assignment(ctx, &ts_sat.expr, value, byte_offset)
        }
        other => Err(anyhow!("Unsupported assignment target: {:?}", other)),
    }
}

/// Not spellable in source, so no target of the pattern can resolve to it.
pub(crate) const DESTRUCT_SOURCE: &str = "#destruct_source";

/// A destructuring assignment whose value is used needs the statement
/// lowering: one read of the source, the iterator protocol for an array
/// pattern, and a temp for a computed key beside an object rest (it needs
/// `try`, `if` and `let`). It runs as `((s) => { <pat> = s; return s; })(value)`:
/// the arrow keeps `this`, `arguments` and `super` lexical, and the source is
/// evaluated once. A pattern holding an `await` or `yield` of the enclosing
/// function keeps the same builder: the suspension passes replay its
/// statements in that function (`perry_transform::suspending_iife`).
fn assignment_iife(
    ctx: &mut LoweringContext,
    pat: &ast::AssignTargetPat,
    value: Box<Expr>,
) -> Result<Expr> {
    use swc_common::DUMMY_SP;
    let source = || ast::Ident::new_no_ctxt(DESTRUCT_SOURCE.into(), DUMMY_SP);
    let assign = ast::Stmt::Expr(ast::ExprStmt {
        span: DUMMY_SP,
        expr: Box::new(ast::Expr::Assign(ast::AssignExpr {
            span: DUMMY_SP,
            op: ast::AssignOp::Assign,
            left: ast::AssignTarget::Pat(pat.clone()),
            right: Box::new(ast::Expr::Ident(source())),
        })),
    });
    let ret = ast::Stmt::Return(ast::ReturnStmt {
        span: DUMMY_SP,
        arg: Some(Box::new(ast::Expr::Ident(source()))),
    });
    let arrow = ast::ArrowExpr {
        params: vec![ast::Pat::Ident(source().into())],
        body: Box::new(ast::ArrowFunctionBody::FunctionBody(ast::FunctionBody {
            span: DUMMY_SP,
            stmts: vec![assign, ret],
        })),
        ..Default::default()
    };
    ctx.next_scope_runs_in_place = true;
    Ok(Expr::Call {
        callee: Box::new(super::expr_function::lower_arrow(ctx, &arrow)?),
        args: vec![*value],
        type_args: Vec::new(),
        byte_offset: pat.span().lo.0,
        byte_end: 0,
        callee_text: None,
    })
}

/// `node` holds an `await` or `yield` of the function being lowered (not of
/// a nested function). Only statements order a suspension against the code
/// around it: a spread object literal keeps the builder, whose statements the
/// suspension passes replay in the enclosing function
/// (`perry_transform::suspending_iife`).
pub(super) fn suspends<N: swc_ecma_visit::VisitWith<SuspendScan>>(node: &N) -> bool {
    let mut scan = SuspendScan::default();
    node.visit_with(&mut scan);
    scan.awaits || scan.yields
}

/// `node` holds a `yield` of the function being lowered: a generator's
/// `return()` can end the evaluation there.
pub(crate) fn yields<N: swc_ecma_visit::VisitWith<SuspendScan>>(node: &N) -> bool {
    let mut scan = SuspendScan::default();
    node.visit_with(&mut scan);
    scan.yields
}

#[derive(Default)]
pub(crate) struct SuspendScan {
    awaits: bool,
    yields: bool,
}

impl swc_ecma_visit::Visit for SuspendScan {
    fn visit_await_expr(&mut self, node: &ast::AwaitExpr) {
        self.awaits = true;
        swc_ecma_visit::VisitWith::visit_children_with(node, self);
    }
    fn visit_yield_expr(&mut self, _: &ast::YieldExpr) {
        self.yields = true;
    }
    fn visit_function(&mut self, _: &ast::Function) {}
    fn visit_arrow_expr(&mut self, _: &ast::ArrowExpr) {}
}

/// #5437: prepend a once-evaluated object prelude (`LocalSet(tmp, object)`)
/// in front of an assignment expression that references the temp from both
/// `target` and `receiver`. `None` ⇒ the object was pure and used in place.
fn wrap_assign_object_prelude(prelude: Option<Expr>, e: Expr) -> Expr {
    match prelude {
        Some(p) => Expr::Sequence(vec![p, e]),
        None => e,
    }
}

/// The `BinaryOp` a plain compound assignment (`+=`, `*=`, `<<=`, …) reads-and-
/// writes with. Returns `None` for `=` and the logical assignments
/// (`&&=`/`||=`/`??=`), which are not simple read-op-write.
fn compound_binary_op(op: ast::AssignOp) -> Option<BinaryOp> {
    use ast::AssignOp::*;
    Some(match op {
        AddAssign => BinaryOp::Add,
        SubAssign => BinaryOp::Sub,
        MulAssign => BinaryOp::Mul,
        DivAssign => BinaryOp::Div,
        ModAssign => BinaryOp::Mod,
        BitAndAssign => BinaryOp::BitAnd,
        BitOrAssign => BinaryOp::BitOr,
        BitXorAssign => BinaryOp::BitXor,
        LShiftAssign => BinaryOp::Shl,
        RShiftAssign => BinaryOp::Shr,
        ZeroFillRShiftAssign => BinaryOp::UShr,
        ExpAssign => BinaryOp::Pow,
        Assign | AndAssign | OrAssign | NullishAssign => return None,
    })
}

/// Whether evaluating `e` twice could be observed: anything but a name, a
/// literal, `this`, or reads and arithmetic over those. Conservative: a shape
/// not listed counts as side-effecting.
fn may_have_side_effects(e: &ast::Expr) -> bool {
    match e {
        ast::Expr::Ident(_) | ast::Expr::This(_) | ast::Expr::Lit(_) => false,
        ast::Expr::Paren(p) => may_have_side_effects(&p.expr),
        ast::Expr::TsAs(t) => may_have_side_effects(&t.expr),
        ast::Expr::TsNonNull(t) => may_have_side_effects(&t.expr),
        ast::Expr::TsSatisfies(t) => may_have_side_effects(&t.expr),
        ast::Expr::TsTypeAssertion(t) => may_have_side_effects(&t.expr),
        ast::Expr::Member(m) => {
            may_have_side_effects(&m.obj)
                || matches!(&m.prop, ast::MemberProp::Computed(c) if may_have_side_effects(&c.expr))
        }
        ast::Expr::Bin(b) => may_have_side_effects(&b.left) || may_have_side_effects(&b.right),
        ast::Expr::Unary(u) => u.op == ast::UnaryOp::Delete || may_have_side_effects(&u.arg),
        ast::Expr::Cond(c) => {
            may_have_side_effects(&c.test)
                || may_have_side_effects(&c.cons)
                || may_have_side_effects(&c.alt)
        }
        _ => true,
    }
}

/// `super.x op= v` / `super[k] op= v`, also `&&=`, `||=` and `??=`. The key
/// expression runs once; the read starts at the home object's prototype and
/// the store goes through the same reference (ECMA-262 13.3.7.3, 13.15.2).
fn compound_super_assign(
    ctx: &mut LoweringContext,
    assign: &ast::AssignExpr,
) -> Result<Option<Expr>> {
    let ast::AssignTarget::Simple(ast::SimpleAssignTarget::SuperProp(target)) = &assign.left else {
        return Ok(None);
    };
    let (logical, binary) = (
        logical_assignment_op(assign.op),
        compound_binary_op(assign.op),
    );
    if logical.is_none() && binary.is_none() {
        return Ok(None);
    }
    let Some(home) = super::expr_misc::super_home(ctx) else {
        return Ok(None);
    };
    let reference = SuperReference::lower(ctx, home, &target.prop)?;
    let read = Box::new(reference.read());
    let right = Box::new(lower_expr(ctx, &assign.right)?);
    let byte_offset = assign.span.lo.0;
    let body = match (logical, binary) {
        (Some(op), _) => Expr::Logical {
            byte_offset,
            op,
            left: read,
            right: Box::new(reference.store(*right)),
        },
        (None, Some(op)) => reference.store(Expr::Binary {
            byte_offset,
            op,
            left: read,
            right,
        }),
        (None, None) => unreachable!("checked above"),
    };
    Ok(Some(reference.bind(body)))
}

/// The `super` property of `(super.x as any) = v` or `(super.x) = v`: neither
/// parentheses nor a type-only wrapper changes the reference.
fn wrapped_super_target(left: &ast::AssignTarget) -> Option<&ast::SuperPropExpr> {
    let ast::AssignTarget::Simple(target) = left else {
        return None;
    };
    let inner = match target {
        ast::SimpleAssignTarget::Paren(x) => &x.expr,
        ast::SimpleAssignTarget::TsAs(x) => &x.expr,
        ast::SimpleAssignTarget::TsNonNull(x) => &x.expr,
        ast::SimpleAssignTarget::TsTypeAssertion(x) => &x.expr,
        ast::SimpleAssignTarget::TsSatisfies(x) => &x.expr,
        _ => return None,
    };
    match super::expr_call::unwrap_call_callee_ts_wrappers(inner) {
        ast::Expr::SuperProp(target) => Some(target),
        _ => None,
    }
}

/// `super.x++`, `--super[k]` (ECMA-262 13.4): ToNumeric of the old value, then
/// one step in the type of that value, stored through the same reference.
pub(super) fn lower_super_update(
    ctx: &mut LoweringContext,
    update: &ast::UpdateExpr,
    target: &ast::SuperPropExpr,
) -> Result<Expr> {
    let home = super::expr_misc::super_home(ctx)
        .ok_or_else(|| anyhow!("super property outside of a method"))?;
    let reference = SuperReference::lower(ctx, home, &target.prop)?;
    let body = read_step_store(ctx, update, reference.read(), |_, value| {
        Ok(reference.store(value))
    })?;
    Ok(reference.bind(body))
}

/// The value of `++r` or `r--` for a reference with its own read and store.
pub(super) fn read_step_store(
    ctx: &mut LoweringContext,
    update: &ast::UpdateExpr,
    read: Expr,
    store: impl FnOnce(&mut LoweringContext, Expr) -> Result<Expr>,
) -> Result<Expr> {
    let byte_offset = update.span.lo.0;
    let negate = |value: Expr| Expr::Unary {
        op: UnaryOp::Neg,
        operand: Box::new(value),
    };
    let old = ctx.fresh_local();
    let step = |one: Expr| {
        Box::new(Expr::Binary {
            byte_offset,
            op: match update.op {
                ast::UpdateOp::PlusPlus => BinaryOp::Add,
                ast::UpdateOp::MinusMinus => BinaryOp::Sub,
            },
            left: Box::new(Expr::LocalGet(old)),
            right: Box::new(one),
        })
    };
    let stepped = Expr::Conditional {
        byte_offset,
        condition: Box::new(Expr::Compare {
            byte_offset,
            op: CompareOp::Eq,
            left: Box::new(Expr::TypeOf(Box::new(Expr::LocalGet(old)))),
            right: Box::new(Expr::String("bigint".to_string())),
        }),
        then_expr: step(Expr::BigInt("1".to_string())),
        else_expr: step(Expr::Integer(1)),
    };
    let store = store(ctx, stepped)?;
    let body = Expr::ScopedTemp {
        id: old,
        // Two negations are ToNumeric: they keep a BigInt and every Number,
        // convert the rest once and throw for a Symbol.
        value: Box::new(negate(negate(read))),
        body: Box::new(if update.prefix {
            store
        } else {
            Expr::Sequence(vec![store, Expr::LocalGet(old)])
        }),
    };
    Ok(body)
}

/// A `super` property that is read and then written: its key expression runs
/// once.
struct SuperReference {
    home: Expr,
    key: Expr,
    bound: Option<(LocalId, Expr)>,
}

impl SuperReference {
    fn lower(ctx: &mut LoweringContext, home: Expr, prop: &ast::SuperProp) -> Result<Self> {
        let (key, bound) = match prop {
            ast::SuperProp::Ident(ident) => (Expr::String(ident.sym.to_string()), None),
            ast::SuperProp::Computed(computed) => {
                let value = lower_expr(ctx, &computed.expr)?;
                let id = ctx.fresh_local();
                (Expr::LocalGet(id), Some((id, value)))
            }
        };
        Ok(Self { home, key, bound })
    }

    fn read(&self) -> Expr {
        Expr::ObjectSuperPropertyGet {
            home: Box::new(self.home.clone()),
            key: Box::new(self.key.clone()),
            receiver: Box::new(Expr::This),
        }
    }

    fn store(&self, value: Expr) -> Expr {
        Expr::ObjectSuperPropertySet {
            home: Box::new(self.home.clone()),
            key: Box::new(self.key.clone()),
            value: Box::new(value),
            receiver: Box::new(Expr::This),
        }
    }

    fn bind(self, body: Expr) -> Expr {
        match self.bound {
            Some((id, value)) => Expr::ScopedTemp {
                id,
                value: Box::new(value),
                body: Box::new(body),
            },
            None => body,
        }
    }
}

/// #11797: the expression form of `hoist_compound_member_assign`. The base and
/// a computed key are each evaluated once into a `ScopedTemp`, then the read
/// and the write use the temps; the value is the write's (or, for a logical
/// assignment, the short-circuit's) result. Only taken when the base or key
/// has side effects, so plain `obj.n += 1` / `a[i] += x` keep their lowering.
fn compound_member_assign_once(
    ctx: &mut LoweringContext,
    assign: &ast::AssignExpr,
) -> Result<Option<Expr>> {
    let bin_op = compound_binary_op(assign.op);
    let logical_op = logical_assignment_op(assign.op);
    if bin_op.is_none() && logical_op.is_none() {
        return Ok(None);
    }
    let ast::AssignTarget::Simple(ast::SimpleAssignTarget::Member(member)) = &assign.left else {
        return Ok(None);
    };
    if matches!(member.prop, ast::MemberProp::PrivateName(_)) {
        return Ok(None);
    }
    if let ast::Expr::Ident(obj_ident) = member.obj.as_ref() {
        let n = obj_ident.sym.as_ref();
        if ctx.is_proxy_local(n) || !ctx.active_with_envs_for_ident(n).is_empty() {
            return Ok(None);
        }
    }
    let key_has_effects =
        matches!(&member.prop, ast::MemberProp::Computed(c) if may_have_side_effects(&c.expr));
    if !may_have_side_effects(&member.obj) && !key_has_effects {
        return Ok(None);
    }

    let base = lower_expr(ctx, &member.obj)?;
    let base_id = ctx.fresh_local();
    let (prop, key) = match &member.prop {
        ast::MemberProp::Ident(i) => (Some(i.sym.to_string()), None),
        ast::MemberProp::Computed(c) => {
            (None, Some((ctx.fresh_local(), lower_expr(ctx, &c.expr)?)))
        }
        ast::MemberProp::PrivateName(_) => unreachable!("guarded above"),
    };
    let key_id = key.as_ref().map(|(id, _)| *id);
    let read = match (&prop, key_id) {
        // 13.15.3 step 2: the compound's GetValue, at the member's offset;
        // its PutValue below stands there too (one site pair, UpdateGet + Set).
        (Some(p), _) => Expr::PropertyGet {
            byte_end: 0,
            byte_offset: crate::lower::member_token(member),
            object: Box::new(Expr::LocalGet(base_id)),
            property: p.clone(),
        },
        (None, Some(k)) => Expr::IndexGet {
            element_offset: member.span.lo.0,
            byte_offset: crate::lower::member_token(member),
            byte_end: 0,
            object: Box::new(Expr::LocalGet(base_id)),
            index: Box::new(Expr::LocalGet(k)),
        },
        _ => unreachable!(),
    };
    let write_of = |value: Expr| -> Expr {
        match (&prop, key_id) {
            (Some(p), _) => Expr::PropertySet {
                object: Box::new(Expr::LocalGet(base_id)),
                property: p.clone(),
                value: Box::new(value),
                // ACCSITE1: the compound's PutValue is a store site at the
                // member's offset (13.15.3), with its GetValue beside it.
                byte_offset: crate::lower::member_token(member),
                byte_end: 0,
            },
            (None, Some(k)) => Expr::IndexSet {
                object: Box::new(Expr::LocalGet(base_id)),
                index: Box::new(Expr::LocalGet(k)),
                value: Box::new(value),
                element_offset: member.span.lo.0,
                byte_offset: crate::lower::member_token(member),
                byte_end: 0,
            },
            _ => unreachable!(),
        }
    };
    // RHS once, after the read; a logical assignment writes only on the
    // branch that needs it (`read OP (target = rhs)`).
    let rhs = lower_expr(ctx, &assign.right)?;
    let mut body = match bin_op {
        Some(op) => write_of(Expr::Binary {
            byte_offset: assign.span.lo.0,
            op,
            left: Box::new(read),
            right: Box::new(rhs),
        }),
        None => Expr::Logical {
            byte_offset: assign.span.lo.0,
            op: logical_op.unwrap(),
            left: Box::new(read),
            right: Box::new(write_of(rhs)),
        },
    };
    if let Some((id, value)) = key {
        body = Expr::ScopedTemp {
            id,
            value: Box::new(value),
            body: Box::new(body),
        };
    }
    Ok(Some(Expr::ScopedTemp {
        id: base_id,
        value: Box::new(base),
        body: Box::new(body),
    }))
}

/// #6071: statement-level compound assignment to a member/index target
/// (`a.b op= v;`, `a[k] op= v;`). Spill the base and (computed) key into
/// `Stmt::Let` temps so each is evaluated EXACTLY ONCE, then build the read and
/// the write from those temps. Without this, `lower_assign` lowers the target
/// twice (once as the read operand, once as the write target), double-evaluating
/// the base and a side-effecting computed key (`arr[i++] += 1` was wrong).
///
/// Returns `None` — so the caller falls back to the ordinary expression
/// lowering — for anything that isn't a plain member/index compound assign, or
/// that routes through the proxy / `with` / private-brand paths (those have
/// their own semantics and are left unchanged).
pub(crate) fn hoist_compound_member_assign(
    ctx: &mut LoweringContext,
    assign: &ast::AssignExpr,
) -> Result<Option<Vec<Stmt>>> {
    // A plain compound (`+=`, …) or a logical (`&&=`/`||=`/`??=`) assignment;
    // `=` is not one of these and keeps the ordinary path.
    let bin_op = compound_binary_op(assign.op);
    let logical_op = logical_assignment_op(assign.op);
    if bin_op.is_none() && logical_op.is_none() {
        return Ok(None);
    }
    let ast::AssignTarget::Simple(ast::SimpleAssignTarget::Member(member)) = &assign.left else {
        return Ok(None);
    };
    // Private fields and proxy / `with`-scoped receivers keep the existing path.
    if matches!(member.prop, ast::MemberProp::PrivateName(_)) {
        return Ok(None);
    }
    if let ast::Expr::Ident(obj_ident) = member.obj.as_ref() {
        let n = obj_ident.sym.as_ref();
        if ctx.is_proxy_local(n) || !ctx.active_with_envs_for_ident(n).is_empty() {
            return Ok(None);
        }
    }

    let mut stmts: Vec<Stmt> = Vec::new();
    let spill =
        |ctx: &mut LoweringContext, stmts: &mut Vec<Stmt>, tag: &str, init: Expr| -> LocalId {
            // #10718: carry the SOURCE binding's type onto the temp instead of
            // erasing it to `Any`.
            //
            // The temp is an immutable snapshot of exactly one binding's value
            // (`init` is a bare `LocalGet`), so its type is the source's type
            // by construction — which is why the copy is restricted to that
            // one shape. Erasing it cost the whole element-access tier stack:
            // `a[i] += 1` on an ordinary array spilled `a` and `i` into two
            // `Any` temps, which erased BOTH the receiver's array-ness and the
            // index's integer-ness, so the read and the write fell all the way
            // to `js_object_get_index_polymorphic` /
            // `js_object_set_index_polymorphic` — the generic OBJECT property
            // path, with per-element index stringification and shape/descriptor
            // table work. Measured: 948 instructions per element for
            // `a[i] += 1` against 16 for `a[i] = k + i` on the same array, and
            // a `number[]` annotation did not help because this erasure
            // happens before codegen ever sees it.
            let ty = match &init {
                Expr::This => ctx
                    .current_class
                    .clone()
                    .map(Type::Named)
                    .unwrap_or(Type::Any),
                Expr::LocalGet(src) => ctx
                    .lookup_local_type_by_id(*src)
                    .cloned()
                    .unwrap_or(Type::Any),
                _ => Type::Any,
            };
            let id = ctx.fresh_local();
            stmts.push(Stmt::Let {
                lexical: false,
                byte_offset: assign.span.lo.0,
                id,
                name: format!("__cmpd_{}_{}", tag, id),
                ty,
                mutable: false,
                init: Some(init),
            });
            id
        };

    // Base and computed key, each evaluated once.
    //
    // A read of an immutable binding (`const`, a `const` for-of/for-in head)
    // already IS evaluated once: nothing can assign the binding between the
    // spill and the write, so the read and the write may name the binding
    // itself. Spilling it anyway is not free. The copy is a second
    // pointer-typed local, so every `bi.vx -= e` paid a string-addref test,
    // a shadow-slot bind and an incremental-mark root-shading gate for a value
    // that was already rooted in `bi`'s own slot, and the receiver reached
    // codegen as a fresh temp instead of the binding the shape facts are
    // keyed on.
    //
    // A mutable binding keeps its temp: the RHS may assign it
    // (`o.x += (o = p, 1)` must write the old `o`). So does a `const` base
    // whose computed key is spilled: the base read then has to stay ahead of
    // the key's side effects, because reading a `const` in its TDZ throws.
    //
    // An unrebound parameter (`lower::unrebound_params`: never assigned,
    // re-declared or reachable through `arguments` or `eval` anywhere in its
    // function) is read once for the same reason as a `const`, and it has no
    // TDZ in the body, so it needs no temp even when the key is spilled:
    // reading it after the key yields the value read before it, and the read
    // itself has no effect to reorder.
    let immutable_binding = |ctx: &LoweringContext, e: &Expr| match e {
        Expr::LocalGet(id) if ctx.is_local_immutable(*id) => Some(*id),
        _ => None,
    };
    let unrebound_param = |ctx: &LoweringContext, e: &Expr| match e {
        Expr::LocalGet(id) if ctx.unrebound_params.contains(id) => Some(*id),
        _ => None,
    };
    let base = lower_expr(ctx, &member.obj)?;
    let key = match &member.prop {
        ast::MemberProp::Computed(c) => Some(lower_expr(ctx, &c.expr)?),
        _ => None,
    };
    let key_binding = key
        .as_ref()
        .and_then(|k| immutable_binding(ctx, k).or_else(|| unrebound_param(ctx, k)));
    let base_binding = immutable_binding(ctx, &base)
        .filter(|_| key.is_none() || key_binding.is_some())
        .or_else(|| unrebound_param(ctx, &base));
    // `this` with a static key is read in place, like an immutable binding:
    // nothing can rebind `this`, and a static key has no evaluation of its
    // own to order the base read against. In a derived constructor before
    // `super()` the read of `this.p` still happens first, so the TDZ throw is
    // unchanged; once the read succeeded, `this` is initialized and stays the
    // same object for the write. The spill made the receiver a fresh local
    // per statement, so a loop over `this.f op= v` re-guarded `this` on every
    // iteration instead of once in the loop region's preheader.
    // `PERRY_UNBOXED_CLASS_FIELDS=0` restores the spill.
    let this_in_place = matches!(base, Expr::This)
        && matches!(member.prop, ast::MemberProp::Ident(_))
        && crate::fact_flags::unboxed_class_fields();
    let base_ref: Expr = if this_in_place {
        Expr::This
    } else {
        Expr::LocalGet(match base_binding {
            Some(id) => id,
            None => spill(ctx, &mut stmts, "base", base),
        })
    };

    // Property name (static) or computed key spilled to its own temp.
    let prop: Option<String>;
    let key_id: Option<LocalId>;
    match (&member.prop, key) {
        (ast::MemberProp::Ident(i), _) => {
            prop = Some(i.sym.to_string());
            key_id = None;
        }
        (ast::MemberProp::Computed(_), Some(key)) => {
            key_id = Some(match key_binding {
                Some(id) => id,
                None => spill(ctx, &mut stmts, "key", key),
            });
            prop = None;
        }
        (ast::MemberProp::Computed(_), None) => unreachable!("computed key lowered above"),
        (ast::MemberProp::PrivateName(_), _) => unreachable!("guarded above"),
    }

    let read = match (&prop, key_id) {
        // 13.15.3 step 2: the compound's GetValue, at the member's offset.
        (Some(p), _) => Expr::PropertyGet {
            byte_end: 0,
            byte_offset: crate::lower::member_token(member),
            object: Box::new(base_ref.clone()),
            property: p.clone(),
        },
        (None, Some(k)) => Expr::IndexGet {
            element_offset: member.span.lo.0,
            byte_offset: crate::lower::member_token(member),
            byte_end: 0,
            object: Box::new(base_ref.clone()),
            index: Box::new(Expr::LocalGet(k)),
        },
        _ => unreachable!(),
    };

    // A write of `value` back to the (spilled) target.
    let write_of = |value: Expr| -> Expr {
        match (&prop, key_id) {
            (Some(p), _) => Expr::PropertySet {
                object: Box::new(base_ref.clone()),
                property: p.clone(),
                value: Box::new(value),
                // ACCSITE1: the compound's PutValue is a store site at the
                // member's offset (13.15.3), with its GetValue beside it.
                byte_offset: crate::lower::member_token(member),
                byte_end: 0,
            },
            (None, Some(k)) => Expr::IndexSet {
                object: Box::new(base_ref.clone()),
                index: Box::new(Expr::LocalGet(k)),
                value: Box::new(value),
                element_offset: member.span.lo.0,
                byte_offset: crate::lower::member_token(member),
                byte_end: 0,
            },
            _ => unreachable!(),
        }
    };

    // RHS is evaluated once. Compound: unconditionally, after the read (spec
    // order). Logical: only on the branch that writes, so short-circuit
    // semantics are preserved (`a[k] ||= v` doesn't write when `a[k]` is truthy).
    let rhs = lower_expr(ctx, &assign.right)?;
    let final_expr = if let Some(op) = bin_op {
        write_of(Expr::Binary {
            byte_offset: assign.span.lo.0,
            op,
            left: Box::new(read),
            right: Box::new(rhs),
        })
    } else {
        // `read OP (target = rhs)` — mirrors `lower_logical_assignment`.
        Expr::Logical {
            byte_offset: assign.span.lo.0,
            op: logical_op.unwrap(),
            left: Box::new(read),
            right: Box::new(write_of(rhs)),
        }
    };
    stmts.push(Stmt::Expr(final_expr));
    Ok(Some(stmts))
}
