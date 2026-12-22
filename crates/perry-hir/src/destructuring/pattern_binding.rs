//! Recursive lowering of binding patterns (`let { a, b } = expr`).

use super::array_fast::{self, ArraySource};
use super::*;
use swc_common::Spanned;

fn is_global_this_value(ctx: &LoweringContext, expr: &Expr) -> bool {
    matches!(expr, Expr::GlobalGet(_))
        || matches!(
            expr,
            Expr::PropertyGet { object, property, .. }
                if matches!(object.as_ref(), Expr::GlobalGet(_))
                    && property == "globalThis"
        )
        || matches!(expr, Expr::LocalGet(id) if ctx.global_this_aliases.contains(id))
}

fn global_this_constructor_alias(name: &str) -> Option<&'static str> {
    match name {
        "URL" => Some("URL"),
        "URLSearchParams" => Some("URLSearchParams"),
        "TextEncoder" => Some("TextEncoder"),
        "TextDecoder" => Some("TextDecoder"),
        "Blob" => Some("Blob"),
        "File" => Some("File"),
        "FormData" => Some("FormData"),
        "Headers" => Some("Headers"),
        "Request" => Some("Request"),
        "Response" => Some("Response"),
        _ => None,
    }
}

fn is_global_this_fetch_constructor(name: &str) -> bool {
    matches!(
        name,
        "Blob" | "File" | "FormData" | "Headers" | "Request" | "Response"
    )
}

/// Allocate a fresh internal local for destructuring scaffolding.
fn fresh_destruct_local(ctx: &mut LoweringContext, ty: Type) -> (LocalId, String) {
    let id = ctx.fresh_local();
    let name = format!("__destruct_{}", id);
    ctx.locals.push((name.clone(), id, ty));
    (id, name)
}

/// Lower a destructuring-default initializer, applying NamedEvaluation when the
/// binding target is a single name and the initializer is an anonymous function
/// / arrow / class. Per spec (SingleNameBinding / KeyedBindingInitialization),
/// `let { x = function(){} } = {}` and `let [ x = () => {} ] = []` name the
/// function after `x` (`x.name === "x"`). The closure-lowering paths read
/// `ctx.assignment_inferred_name`; a named function expression ignores it, so
/// `[ xFn = function x(){} ]` correctly keeps `"x"`.
pub(super) fn lower_default_named(
    ctx: &mut LoweringContext,
    default_expr: &ast::Expr,
    binding_name: Option<&str>,
) -> Result<Expr> {
    if let Some(name) = binding_name {
        if crate::lower::expr_assign::rhs_accepts_assignment_name(default_expr) {
            let old = ctx.assignment_inferred_name.replace(name.to_string());
            let result = lower_expr(ctx, default_expr);
            ctx.assignment_inferred_name = old;
            return result;
        }
    }
    lower_expr(ctx, default_expr)
}

/// The binding name to use for NamedEvaluation of a `Pat::Assign` target — only
/// a single `BindingIdentifier` qualifies (nested array/object patterns don't).
fn single_name_target(pat: &ast::Pat) -> Option<String> {
    match pat {
        ast::Pat::Ident(ident) => Some(ident.id.sym.to_string()),
        _ => None,
    }
}

/// Build a call into the runtime iterator-protocol helpers.
pub(super) fn runtime_iterator_call(method: &str, args: Vec<Expr>, byte_offset: u32) -> Expr {
    Expr::NativeMethodCall {
        byte_offset,
        module: "__perry_runtime".to_string(),
        class_name: None,
        object: None,
        method: method.to_string(),
        args,
    }
}

/// `RequireObjectCoercible(source)` for `pattern`: evaluates to the source.
pub(super) fn require_object_coercible(
    source: Expr,
    pattern: &ast::ObjectPat,
    source_name: &PatternSource,
) -> Expr {
    let at = pattern.span.lo.0;
    let text = Expr::String(source_name.nullish_text(pattern));
    let args = vec![source, Expr::Number(f64::from(at)), text];
    runtime_iterator_call("requireObjectCoercible", args, at)
}

/// `value === undefined` — the spec check that gates a destructuring default
/// (`[a = d]`, `{a = d}`) in declarations, parameters and assignments: only
/// `undefined` takes the initializer, a NaN element/property keeps its value
/// (`let [a = 1] = [NaN]` → NaN).
pub(crate) fn is_strictly_undefined(value: Expr, byte_offset: u32) -> Expr {
    Expr::Compare {
        byte_offset,
        op: CompareOp::Eq,
        left: Box::new(value),
        right: Box::new(Expr::Undefined),
    }
}

/// Pull the next value from `iter` into `value_id`, honoring the `done` flag.
/// Mirrors the assignment-destructuring `iterator_next_value_stmts`:
///   if (done) { value = undefined; }
///   else { step = IteratorNext(iter); if (step.done) { done = true; value = undefined } else value = step.value }
fn iterator_next_value_stmts(
    ctx: &mut LoweringContext,
    iter_id: LocalId,
    next_id: LocalId,
    done_id: LocalId,
    value_id: LocalId,
    track_step_failure: bool,
    read_value: bool,
    byte_offset: u32,
) -> Vec<Stmt> {
    let (step_id, step_name) = fresh_destruct_local(ctx, Type::Boolean);
    let mut pull_next = vec![
        Stmt::Let {
            lexical: false,
            byte_offset,
            id: step_id,
            name: step_name,
            ty: Type::Boolean,
            mutable: false,
            init: Some(runtime_iterator_call(
                "iteratorStep",
                vec![
                    Expr::LocalGet(iter_id),
                    Expr::LocalGet(next_id),
                    Expr::LocalSet(
                        value_id,
                        Box::new(Expr::NativeMethodCall {
                            byte_offset,
                            module: "__perry_runtime".into(),
                            class_name: None,
                            object: None,
                            method: "iteratorStepOutput".into(),
                            args: vec![],
                        }),
                    ),
                    Expr::Bool(read_value),
                ],
                byte_offset,
            )),
        },
        Stmt::If {
            condition: Expr::Compare {
                byte_offset,
                op: CompareOp::Eq,
                left: Box::new(Expr::LocalGet(step_id)),
                right: Box::new(Expr::Bool(true)),
            },
            then_branch: vec![Stmt::Expr(Expr::LocalSet(
                done_id,
                Box::new(Expr::Bool(true)),
            ))],
            // IteratorStepValue already owns publication to the output slot.
            else_branch: Some(vec![]),
        },
    ];

    // IteratorStepValue marks [[Done]] on a next/done/value failure. Only
    // a successfully obtained value leaves the iterator open for binding errors.
    if track_step_failure {
        pull_next.insert(
            0,
            Stmt::Expr(Expr::LocalSet(done_id, Box::new(Expr::Bool(true)))),
        );
        if let Stmt::If {
            else_branch: Some(value_body),
            ..
        } = pull_next.last_mut().unwrap()
        {
            value_body.push(Stmt::Expr(Expr::LocalSet(
                done_id,
                Box::new(Expr::Bool(false)),
            )));
        }
    }

    vec![Stmt::If {
        condition: Expr::Compare {
            byte_offset,
            op: CompareOp::Eq,
            left: Box::new(Expr::LocalGet(done_id)),
            right: Box::new(Expr::Bool(true)),
        },
        then_branch: vec![Stmt::Expr(Expr::LocalSet(
            value_id,
            Box::new(Expr::Undefined),
        ))],
        else_branch: Some(pull_next),
    }]
}

/// Lower an array binding pattern using the iterator protocol (spec
/// §8.5.2/8.5.3 IteratorBindingInitialization). Replaces the legacy index-based
/// (`tmp[0]`, `tmp[1]`) lowering, which never invoked `Symbol.iterator`, never
/// closed the iterator, and could not destructure non-array iterables. Each
/// element pulls via `IteratorStep`/`IteratorValue`; holes still advance the
/// iterator; a rest element drains the remainder; and the iterator is closed
/// (`IteratorClose`) on both normal completion (when not exhausted) and on any
/// abrupt completion from a default initializer or nested pattern.
pub(crate) fn lower_array_pattern_binding(
    ctx: &mut LoweringContext,
    arr_pat: &ast::ArrayPat,
    mut source: ArraySource,
    mutable: bool,
    is_var_decl: bool,
    result: &mut Vec<Stmt>,
) -> Result<()> {
    let (iter_id, iter_name) = fresh_destruct_local(ctx, Type::Any);
    result.push(Stmt::Let {
        lexical: false,
        byte_offset: arr_pat.span.lo.0,
        id: iter_id,
        name: iter_name,
        ty: Type::Any,
        mutable: false,
        init: Some(source.iter_init(iter_id)),
    });
    let (next_id, next_name) = fresh_destruct_local(ctx, Type::Any);
    result.push(Stmt::Let {
        lexical: false,
        byte_offset: arr_pat.span.lo.0,
        id: next_id,
        name: next_name,
        ty: Type::Any,
        mutable: false,
        init: Some(source.next_init(iter_id, arr_pat.span.lo.0)),
    });
    let (done_id, done_name) = fresh_destruct_local(ctx, Type::Boolean);
    result.push(Stmt::Let {
        lexical: false,
        byte_offset: arr_pat.span.lo.0,
        id: done_id,
        name: done_name,
        ty: Type::Boolean,
        mutable: true,
        init: Some(Expr::Bool(false)),
    });

    let track_step_failure = array_pattern_body_can_complete_abruptly(arr_pat);
    let mut body: Vec<Stmt> = Vec::new();
    for (idx, elem) in arr_pat.elems.iter().enumerate() {
        match elem {
            // Elision (`[, x]`) — advance the iterator and discard the value.
            None => {
                let (value_id, value_name) = fresh_destruct_local(ctx, Type::Any);
                body.push(Stmt::Let {
                    lexical: false,
                    byte_offset: arr_pat.span.lo.0,
                    id: value_id,
                    name: value_name,
                    ty: Type::Any,
                    mutable: true,
                    init: Some(Expr::Undefined),
                });
                let pull = iterator_next_value_stmts(
                    ctx,
                    iter_id,
                    next_id,
                    done_id,
                    value_id,
                    track_step_failure,
                    false,
                    arr_pat.span.lo.0,
                );
                body.extend(source.pull(idx, value_id, pull));
            }
            // Rest element (`[...rest]`) — drain the remainder into an array.
            Some(ast::Pat::Rest(rest_pat)) => {
                let (rest_id, rest_name) = fresh_destruct_local(ctx, Type::Any);
                let mut rest_done_id = done_id;
                if track_step_failure {
                    let (saved_done_id, rest_done_name) = fresh_destruct_local(ctx, Type::Boolean);
                    body.push(Stmt::Let {
                        lexical: false,
                        byte_offset: arr_pat.span.lo.0,
                        id: saved_done_id,
                        name: rest_done_name,
                        ty: Type::Boolean,
                        mutable: false,
                        init: Some(Expr::LocalGet(done_id)),
                    });
                    body.push(Stmt::Expr(Expr::LocalSet(
                        done_id,
                        Box::new(Expr::Bool(true)),
                    )));
                    rest_done_id = saved_done_id;
                }
                body.extend(source.rest(
                    ctx,
                    rest_id,
                    rest_name,
                    iter_id,
                    next_id,
                    rest_done_id,
                    arr_pat.span.lo.0,
                ));
                // Draining exhausts the iterator, so it is now done.
                body.push(Stmt::Expr(Expr::LocalSet(
                    done_id,
                    Box::new(Expr::Bool(true)),
                )));
                lower_pattern_binding_into(
                    ctx,
                    &rest_pat.arg,
                    Expr::LocalGet(rest_id),
                    &PatternSource::Unnamed,
                    mutable,
                    is_var_decl,
                    &mut body,
                )?;
                break;
            }
            Some(elem_pat) => {
                let (value_id, value_name) = fresh_destruct_local(ctx, Type::Any);
                body.push(Stmt::Let {
                    lexical: false,
                    byte_offset: arr_pat.span.lo.0,
                    id: value_id,
                    name: value_name,
                    ty: Type::Any,
                    mutable: true,
                    init: Some(Expr::Undefined),
                });
                let pull = iterator_next_value_stmts(
                    ctx,
                    iter_id,
                    next_id,
                    done_id,
                    value_id,
                    track_step_failure,
                    true,
                    arr_pat.span.lo.0,
                );
                body.extend(source.pull(idx, value_id, pull));

                // A `Pat::Assign` element carries a default initializer that is
                // evaluated lazily, only when the pulled value is `undefined`.
                if let ast::Pat::Assign(assign_pat) = elem_pat {
                    let default_val = lower_default_named(
                        ctx,
                        &assign_pat.right,
                        single_name_target(&assign_pat.left).as_deref(),
                    )?;
                    let with_default = Expr::Conditional {
                        byte_offset: assign_pat.span.lo.0,
                        condition: Box::new(is_strictly_undefined(
                            Expr::LocalGet(value_id),
                            assign_pat.span.lo.0,
                        )),
                        then_expr: Box::new(default_val),
                        else_expr: Box::new(Expr::LocalGet(value_id)),
                    };
                    lower_pattern_binding_into(
                        ctx,
                        &assign_pat.left,
                        with_default,
                        &PatternSource::of(&assign_pat.right),
                        mutable,
                        is_var_decl,
                        &mut body,
                    )?;
                } else {
                    lower_pattern_binding_into(
                        ctx,
                        elem_pat,
                        Expr::LocalGet(value_id),
                        &PatternSource::Unnamed,
                        mutable,
                        is_var_decl,
                        &mut body,
                    )?;
                }
            }
        }
    }

    // Close the iterator: on any abrupt completion from the body (default
    // initializer / nested pattern throwing), and again on normal completion
    // when the iterator was not exhausted.
    // Every write to this private bit constructs a Boolean. Reify that
    // predicate at the completion boundary, rather than asking codegen to
    // infer a stable initializer type for a deliberately mutable local.
    let completion_done = Expr::Compare {
        byte_offset: arr_pat.span.lo.0,
        op: CompareOp::Eq,
        left: Box::new(Expr::LocalGet(done_id)),
        right: Box::new(Expr::Bool(true)),
    };
    let close_stmt = source.close(Stmt::Expr(runtime_iterator_call(
        "iteratorCloseIfNotDone",
        vec![Expr::LocalGet(iter_id), completion_done.clone()],
        arr_pat.span.lo.0,
    )));
    if !track_step_failure {
        // Every element is a hole or a plain binding identifier (possibly as
        // the rest target). The only abrupt completions left in the body come
        // from IteratorStep/IteratorValue themselves (`next()`, or the result's
        // `done`/`value` getters, throwing), and the spec marks the iterator
        // `[[Done]]` on exactly those, so IteratorBindingInitialization's
        // IteratorClose never runs for them. Binding an identifier cannot
        // throw. The `try` therefore guards nothing — and entering one costs a
        // runtime savepoint capture on every destructuring.
        result.extend(body);
        result.push(close_stmt);
        result.extend(source.release(&[iter_id, next_id]));
        return Ok(());
    }
    let (finally, forof_completion) =
        close_on_generator_return(ctx, arr_pat, &source, iter_id, done_id, &mut body);
    let (exc_id, exc_name) = fresh_destruct_local(ctx, Type::Any);
    result.push(Stmt::Try {
        byte_offset: arr_pat.span.lo.0,
        body,
        catch: Some(CatchClause {
            param: Some((exc_id, exc_name)),
            body: vec![
                source.close(Stmt::Expr(runtime_iterator_call(
                    "iteratorCloseOnThrow",
                    vec![
                        Expr::LocalGet(iter_id),
                        completion_done,
                        Expr::LocalGet(exc_id),
                    ],
                    arr_pat.span.lo.0,
                ))),
                Stmt::Throw(Expr::LocalGet(exc_id)),
            ],
        }),
        finally,
        forof_completion,
    });
    result.push(close_stmt);
    result.extend(source.release(&[iter_id, next_id]));

    Ok(())
}

/// The `finally` (and its completion local) that closes the iterator when a
/// generator's `return()` ends the pattern at a `yield` it holds: neither the
/// `catch` nor the statements after the `try` run then. The generator
/// transform sets the local to 1 for that completion only. `done` is set
/// first, so an error thrown by the close does not close again.
pub(super) fn close_on_generator_return(
    ctx: &mut LoweringContext,
    arr_pat: &ast::ArrayPat,
    source: &super::array_fast::ArraySource,
    iter_id: LocalId,
    done_id: LocalId,
    body: &mut Vec<Stmt>,
) -> (Option<Vec<Stmt>>, Option<LocalId>) {
    if !crate::lower::expr_assign::yields(arr_pat) {
        return (None, None);
    }
    let byte_offset = arr_pat.span.lo.0;
    let (completion_id, completion_name) = fresh_destruct_local(ctx, Type::Number);
    body.insert(
        0,
        Stmt::Let {
            lexical: false,
            byte_offset,
            id: completion_id,
            name: completion_name,
            ty: Type::Number,
            mutable: true,
            init: Some(Expr::Number(0.0)),
        },
    );
    let is = |id, value| Expr::Compare {
        byte_offset,
        op: CompareOp::Eq,
        left: Box::new(Expr::LocalGet(id)),
        right: Box::new(value),
    };
    let finally = vec![Stmt::If {
        condition: Expr::Logical {
            byte_offset,
            op: LogicalOp::And,
            left: Box::new(is(completion_id, Expr::Number(1.0))),
            right: Box::new(is(done_id, Expr::Bool(false))),
        },
        then_branch: vec![
            Stmt::Expr(Expr::LocalSet(done_id, Box::new(Expr::Bool(true)))),
            source.close(Stmt::Expr(runtime_iterator_call(
                "iteratorCloseIfNotDone",
                vec![Expr::LocalGet(iter_id), Expr::Bool(false)],
                byte_offset,
            ))),
        ],
        else_branch: None,
    }];
    (Some(finally), Some(completion_id))
}

/// Whether evaluating an array binding pattern's element bindings can complete
/// abruptly OTHER than through the iterator's own step/value operations — the
/// completions that require `IteratorClose`. A default initializer runs user
/// code, and a nested pattern reads properties or opens another iterator;
/// holes and plain identifiers (including a rest identifier) bind without
/// evaluating anything.
fn array_pattern_body_can_complete_abruptly(arr_pat: &ast::ArrayPat) -> bool {
    arr_pat.elems.iter().any(|elem| match elem {
        None | Some(ast::Pat::Ident(_)) => false,
        Some(ast::Pat::Rest(rest)) => !matches!(rest.arg.as_ref(), ast::Pat::Ident(_)),
        Some(_) => true,
    })
}

/// Recursively lower a binding pattern against a source expression, producing
/// `Let` statements that declare each bound variable.
///
/// This is the single source of truth for destructuring binding patterns. It
/// handles:
/// - `Pat::Ident(x)`     → `let x = <source>`
/// - `Pat::Assign(p = d)`→ `let tmp = <source>; <recurse on p with tmp !== undefined ? tmp : d>`
/// - `Pat::Array([...])`→ materialize source in a temp, then recurse on each
///   element with `tmp[i]` as the source. Handles `Pat::Rest` (last element)
///   via `ArraySlice` and skips holes (`None`) like `[a, , c]`.
/// - `Pat::Object({...})`→ materialize source in a temp, then for each prop
///   recurse on the value pattern with `tmp.key` (or `tmp[expr]` for computed
///   keys) as the source. `Assign` shorthand props apply defaults inline.
///   `Rest` props use `ObjectRest` with the list of explicitly-destructured keys.
pub(crate) fn lower_pattern_binding(
    ctx: &mut LoweringContext,
    pat: &ast::Pat,
    source: Expr,
    source_name: &PatternSource,
    mutable: bool,
    is_var_decl: bool,
) -> Result<Vec<Stmt>> {
    let mut result = Vec::new();
    lower_pattern_binding_into(
        ctx,
        pat,
        source,
        source_name,
        mutable,
        is_var_decl,
        &mut result,
    )?;
    Ok(result)
}

/// #10086: `const [a, b] = <spread-free array literal / statically-proven
/// array>` — bind the pattern through the guarded non-iterator arm.
///
/// A declaration entry point of its own rather than a flag on
/// [`lower_pattern_binding`], because the proof is a property of the TOP-level
/// pattern and its initializer: a nested pattern's source is an element of
/// unknown type, and every recursive call keeps the plain iterator lowering.
/// `setup` holds the statements the plan already emitted (the literal's element
/// spills, or the source spill, plus the guard read) and is extended in place.
pub(crate) fn lower_array_pattern_binding_guarded(
    ctx: &mut LoweringContext,
    arr_pat: &ast::ArrayPat,
    plan: array_fast::FastPlan,
    mutable: bool,
    is_var_decl: bool,
    setup: &mut Vec<Stmt>,
) -> Result<()> {
    lower_array_pattern_binding(
        ctx,
        arr_pat,
        ArraySource::Guarded(plan),
        mutable,
        is_var_decl,
        setup,
    )
}

pub(crate) fn lower_pattern_binding_into(
    ctx: &mut LoweringContext,
    pat: &ast::Pat,
    source: Expr,
    source_name: &PatternSource,
    mutable: bool,
    // Only a `var` declaration may reuse a function-scoped hoisted slot for a
    // destructured leaf (see the `Pat::Ident` `None` arm). A `let`/`const`
    // destructuring leaf must always allocate a fresh lexical binding, even when
    // an outer hoisted `var` of the same name is in scope, or it would alias the
    // outer slot and break shadowing.
    is_var_decl: bool,
    result: &mut Vec<Stmt>,
) -> Result<()> {
    match pat {
        ast::Pat::Ident(ident) => {
            let name = ident.id.sym.to_string();
            // A destructured leaf is a fresh lexical binding just like a
            // simple `let`/`const` declarator. Minified bundles routinely
            // reuse short names, so hide any native-instance classification
            // left by an unrelated earlier binding before lowering uses of
            // this local. Otherwise `{ install: z }` can inherit a prior
            // `z = childProcess.spawn(...)` tag and misroute `z.call(...)`
            // through child_process native dispatch.
            ctx.shadow_native_instance_if_present(&name);
            let ty = ident
                .type_ann
                .as_ref()
                .map(|ann| extract_ts_type(&ann.type_ann))
                .unwrap_or(Type::Any);
            // Reuse a forward-pre-registered (boxed) local when an earlier
            // closure captured this destructured binding before its declaration
            // (the function-body Phase 1.6 pass, span-keyed). Without this the
            // closure's box and this binding's slot diverge.
            let id = match ctx.lexical_forward_decls.remove(&ident.id.span.lo.0) {
                Some(pre_id) => {
                    if let Some((_, _, ety)) = ctx
                        .locals
                        .iter_mut()
                        .rev()
                        .find(|(_, lid, _)| *lid == pre_id)
                    {
                        *ety = ty.clone();
                    }
                    pre_id
                }
                None if ctx.scope_depth == 0
                    && ctx.inside_block_scope == 0
                    && ctx.pre_registered_module_vars.remove(&name) =>
                {
                    // #5358: reuse the slot pre-registered by the module-level
                    // forward-declaration pass for a destructured leaf
                    // (`const { src, t } = require(...)` at the bottom of a
                    // file). An earlier class/function body already resolved
                    // `src`/`t` to this id; allocating a fresh one here would
                    // strand that reference on an undefined slot.
                    ctx.pre_registered_module_var_decls.remove(&name);
                    let id = ctx.lookup_local(&name).unwrap();
                    if let Some(existing_ty) = ctx.locals.lookup_type_mut(&name) {
                        *existing_ty = ty.clone();
                    }
                    id
                }
                None if is_var_decl => {
                    // Reuse a pre-hoisted (boxed) FUNCTION-scoped `var` slot
                    // for a destructured leaf. The esbuild semver shape
                    //   const consumer = ((nCO, nSq) => {
                    //     class _T8 { parse() { … QSq[dSq.COMPARATOR] … } }
                    //     nSq.exports = _T8;
                    //     var { safeRe: QSq, t: dSq } = bV6();   // ← declared AFTER
                    //   });
                    // hoists `dSq`/`QSq` (predefined + boxed at function entry by
                    // `predefine_var_bindings_in_function_body` /
                    // `pre_register_forward_captured_lets`). The class method
                    // captures the boxed slot. Without reusing that id here the
                    // destructuring leaf allocated a FRESH local, so the `=bV6()`
                    // assignment landed in a different slot than the box the
                    // method captured — the method then read the never-written
                    // box (undefined) and threw `Cannot read properties of
                    // undefined`. Mirror the `Pat::Ident` var-decl reuse in
                    // `destructuring/var_decl.rs`: only a `var`-hoisted binding of
                    // this exact name qualifies, so a shadowing `let`/`const` or
                    // catch param (never in `var_hoisted_ids`) still gets a fresh
                    // binding.
                    ctx.var_declarator_target(&name, ty.clone())
                }
                // `let`/`const` destructuring leaf: always a fresh lexical
                // binding so it shadows (never aliases) an outer hoisted `var`.
                None => ctx.define_local(name.clone(), ty.clone()),
            };
            ctx.record_local_source_span(id, ident.id.span);
            if !mutable {
                ctx.mark_local_immutable(id);
            }
            result.push(Stmt::Let {
                lexical: false,
                byte_offset: pat.span().lo.0,
                id,
                name,
                ty,
                mutable,
                init: Some(source),
            });
            Ok(())
        }
        ast::Pat::Assign(assign_pat) => {
            // `p = default` — apply default when source is undefined.
            // We also need to treat bare IEEE NaN (e.g., from OOB array reads)
            // as undefined, because Perry's number arrays return NaN rather
            // than TAG_UNDEFINED for out-of-bounds indices.
            let tmp_id = ctx.fresh_local();
            let tmp_name = format!("__destruct_{}", tmp_id);
            ctx.locals.push((tmp_name.clone(), tmp_id, Type::Any));
            result.push(Stmt::Let {
                lexical: false,
                byte_offset: pat.span().lo.0,
                id: tmp_id,
                name: tmp_name,
                ty: Type::Any,
                mutable: false,
                init: Some(source),
            });
            let default_val = lower_default_named(
                ctx,
                &assign_pat.right,
                single_name_target(&assign_pat.left).as_deref(),
            )?;
            // A destructuring default applies only when the source is strictly
            // `undefined` (not a genuine NaN value — `let [a = 1] = [NaN]` → NaN).
            let with_default = Expr::Conditional {
                byte_offset: assign_pat.span.lo.0,
                condition: Box::new(is_strictly_undefined(
                    Expr::LocalGet(tmp_id),
                    assign_pat.span.lo.0,
                )),
                then_expr: Box::new(default_val),
                else_expr: Box::new(Expr::LocalGet(tmp_id)),
            };
            lower_pattern_binding_into(
                ctx,
                &assign_pat.left,
                with_default,
                &PatternSource::of(&assign_pat.right),
                mutable,
                is_var_decl,
                result,
            )
        }
        ast::Pat::Array(arr_pat) => {
            // Array binding patterns use the iterator protocol (GetIterator /
            // IteratorStep / IteratorValue / IteratorClose), per spec — not raw
            // index reads. See `lower_array_pattern_binding`.
            let plan = array_fast::FastPlan::new(ctx, source, result, arr_pat.span.lo.0);
            lower_array_pattern_binding(
                ctx,
                arr_pat,
                ArraySource::Guarded(plan),
                mutable,
                is_var_decl,
                result,
            )
        }
        ast::Pat::Object(obj_pat) => {
            // Materialize source into a temp
            let source_is_global_this = is_global_this_value(ctx, &source);
            let obj_ty = obj_pat
                .type_ann
                .as_ref()
                .map(|ann| extract_ts_type(&ann.type_ann))
                .unwrap_or(Type::Any);
            let tmp_id = ctx.fresh_local();
            let tmp_name = format!("__destruct_{}", tmp_id);
            ctx.locals.push((tmp_name.clone(), tmp_id, obj_ty.clone()));
            // RequireObjectCoercible: destructuring a `null`/`undefined` source
            // throws a TypeError even for an empty pattern `{}`, before any
            // property is read.
            //
            // The offset gives the throw its `file:line` under
            // `--debug-symbols`, and the text its wording (`source_text`).
            result.push(Stmt::Let {
                lexical: false,
                byte_offset: pat.span().lo.0,
                id: tmp_id,
                name: tmp_name,
                ty: obj_ty,
                mutable: false,
                init: Some(require_object_coercible(source, obj_pat, source_name)),
            });

            // Collect statically-known keys for rest exclusion tracking.
            let mut static_keys: Vec<String> = Vec::new();
            // Temps holding the once-evaluated value of each COMPUTED destructured
            // key (`{ [expr]: t }`). With a `...rest` the temp holds the property
            // key, so the rest excludes it without running ToPropertyKey again.
            let mut computed_key_temps: Vec<LocalId> = Vec::new();
            let has_rest = obj_pat
                .props
                .iter()
                .any(|p| matches!(p, ast::ObjectPatProp::Rest(_)));

            for prop in &obj_pat.props {
                match prop {
                    ast::ObjectPatProp::KeyValue(kv) => {
                        let key_source = match &kv.key {
                            ast::PropName::Ident(ident) => {
                                let key = ident.sym.to_string();
                                static_keys.push(key.clone());
                                if source_is_global_this {
                                    if let ast::Pat::Ident(alias) = kv.value.as_ref() {
                                        if let Some(class_name) =
                                            global_this_constructor_alias(&key)
                                        {
                                            ctx.register_global_class_alias(
                                                alias.id.sym.to_string(),
                                                class_name.to_string(),
                                            );
                                            if is_global_this_fetch_constructor(class_name) {
                                                ctx.uses_fetch = true;
                                            }
                                        }
                                    }
                                }
                                Expr::PropertyGet {
                                    byte_end: 0,
                                    byte_offset: kv.key.span().lo.0,
                                    object: Box::new(Expr::LocalGet(tmp_id)),
                                    property: key,
                                }
                            }
                            ast::PropName::Str(s) => {
                                let key = s.value.as_str().unwrap_or("").to_string();
                                static_keys.push(key.clone());
                                if source_is_global_this {
                                    if let ast::Pat::Ident(alias) = kv.value.as_ref() {
                                        if let Some(class_name) =
                                            global_this_constructor_alias(&key)
                                        {
                                            ctx.register_global_class_alias(
                                                alias.id.sym.to_string(),
                                                class_name.to_string(),
                                            );
                                            if is_global_this_fetch_constructor(class_name) {
                                                ctx.uses_fetch = true;
                                            }
                                        }
                                    }
                                }
                                Expr::PropertyGet {
                                    byte_end: 0,
                                    byte_offset: kv.key.span().lo.0,
                                    object: Box::new(Expr::LocalGet(tmp_id)),
                                    property: key,
                                }
                            }
                            ast::PropName::Num(n) => {
                                let key = n.value.to_string();
                                static_keys.push(key.clone());
                                Expr::PropertyGet {
                                    byte_end: 0,
                                    byte_offset: kv.key.span().lo.0,
                                    object: Box::new(Expr::LocalGet(tmp_id)),
                                    property: key,
                                }
                            }
                            ast::PropName::Computed(computed) => {
                                // Computed key: const { [prop]: target } = obj.
                                // Evaluate the key ONCE into a temp so the same
                                // value drives both this property read and the
                                // `...rest` exclusion below (#6153) — computed keys
                                // are spec'd to evaluate once.
                                let mut index_expr = lower_expr(ctx, &computed.expr)?;
                                if has_rest {
                                    index_expr = super::helpers::to_property_key(index_expr);
                                }
                                let (key_id, key_name) = fresh_destruct_local(ctx, Type::Any);
                                result.push(Stmt::Let {
                                    lexical: false,
                                    byte_offset: pat.span().lo.0,
                                    id: key_id,
                                    name: key_name,
                                    ty: Type::Any,
                                    mutable: false,
                                    init: Some(index_expr),
                                });
                                computed_key_temps.push(key_id);
                                Expr::IndexGet {
                                    element_offset: 0,
                                    byte_offset: computed.span.lo.0,
                                    byte_end: 0,
                                    object: Box::new(Expr::LocalGet(tmp_id)),
                                    index: Box::new(Expr::LocalGet(key_id)),
                                }
                            }
                            ast::PropName::BigInt(_) => continue,
                        };
                        lower_pattern_binding_into(
                            ctx,
                            &kv.value,
                            key_source,
                            &source_name.property(&kv.key),
                            mutable,
                            is_var_decl,
                            result,
                        )?;
                    }
                    ast::ObjectPatProp::Assign(assign) => {
                        // Shorthand { key } or { key = default }
                        let name = assign.key.sym.to_string();
                        // This arm creates its leaf directly rather than
                        // recursing through `Pat::Ident`, so apply the same
                        // native-instance hygiene here as for keyed, array,
                        // rest, and nested destructuring leaves.
                        ctx.shadow_native_instance_if_present(&name);
                        static_keys.push(name.clone());
                        if source_is_global_this {
                            if let Some(class_name) = global_this_constructor_alias(&name) {
                                ctx.register_global_class_alias(
                                    name.clone(),
                                    class_name.to_string(),
                                );
                                if is_global_this_fetch_constructor(class_name) {
                                    ctx.uses_fetch = true;
                                }
                            }
                        }
                        let ty = assign
                            .key
                            .type_ann
                            .as_ref()
                            .map(|ann| extract_ts_type(&ann.type_ann))
                            .unwrap_or(Type::Any);
                        // Reuse a forward-pre-registered (boxed) local when an
                        // earlier closure forward-captured this `{ key }`
                        // shorthand binding (Phase 1.6, span-keyed) — e.g. the
                        // Next.js tracer's `_export(exports, { SpanKind: () =>
                        // SpanKind })` getter referencing the later `const {
                        // SpanKind } = api`.
                        let id = match ctx.lexical_forward_decls.remove(&assign.key.span.lo.0) {
                            Some(pre_id) => {
                                if let Some((_, _, ety)) = ctx
                                    .locals
                                    .iter_mut()
                                    .rev()
                                    .find(|(_, lid, _)| *lid == pre_id)
                                {
                                    *ety = ty.clone();
                                }
                                pre_id
                            }
                            None if ctx.scope_depth == 0
                                && ctx.inside_block_scope == 0
                                && ctx.pre_registered_module_vars.remove(&name) =>
                            {
                                // #5358: reuse the module-level slot pre-
                                // registered for a `{ key }` shorthand leaf of a
                                // bottom-of-file destructuring require (`const {
                                // src, t } = require('./re.js')` — the canonical
                                // cyclic-dep CJS shape used by semver's
                                // classes/comparator.js). An earlier class/
                                // function body already resolved `src`/`t` to
                                // this id; allocating a fresh one here would
                                // strand that read on an undefined slot and the
                                // destructure's write would land elsewhere.
                                ctx.pre_registered_module_var_decls.remove(&name);
                                let id = ctx.lookup_local(&name).unwrap();
                                if let Some(existing_ty) = ctx.locals.lookup_type_mut(&name) {
                                    *existing_ty = ty.clone();
                                }
                                id
                            }
                            None => ctx.define_local(name.clone(), ty.clone()),
                        };
                        ctx.record_local_source_span(id, assign.key.span);

                        let init_value = if let Some(default_expr) = &assign.value {
                            // Materialize the property read into a temp so we
                            // only evaluate it once (important if the property
                            // getter is side-effecting, but also required for
                            // correct NaN detection).
                            let val_tmp_id = ctx.fresh_local();
                            let val_tmp_name = format!("__destruct_{}", val_tmp_id);
                            ctx.locals
                                .push((val_tmp_name.clone(), val_tmp_id, Type::Any));
                            result.push(Stmt::Let {
                                lexical: false,
                                byte_offset: pat.span().lo.0,
                                id: val_tmp_id,
                                name: val_tmp_name,
                                ty: Type::Any,
                                mutable: false,
                                init: Some(Expr::PropertyGet {
                                    byte_end: 0,
                                    byte_offset: assign.span.lo.0,
                                    object: Box::new(Expr::LocalGet(tmp_id)),
                                    property: name.clone(),
                                }),
                            });
                            let default_val =
                                lower_default_named(ctx, default_expr, Some(name.as_str()))?;
                            Expr::Conditional {
                                byte_offset: assign.span.lo.0,
                                condition: Box::new(is_strictly_undefined(
                                    Expr::LocalGet(val_tmp_id),
                                    assign.span.lo.0,
                                )),
                                then_expr: Box::new(default_val),
                                else_expr: Box::new(Expr::LocalGet(val_tmp_id)),
                            }
                        } else {
                            Expr::PropertyGet {
                                byte_end: 0,
                                byte_offset: assign.span.lo.0,
                                object: Box::new(Expr::LocalGet(tmp_id)),
                                property: name.clone(),
                            }
                        };
                        result.push(Stmt::Let {
                            lexical: false,
                            byte_offset: pat.span().lo.0,
                            id,
                            name,
                            ty,
                            mutable,
                            init: Some(init_value),
                        });
                    }
                    ast::ObjectPatProp::Rest(rest) => {
                        // { ...rest } — clone the object without the destructured
                        // keys. Computed keys are excluded from the copy, not
                        // deleted after it, so their getters run once (#15122).
                        let rest_source = Expr::ObjectRest {
                            object: Box::new(Expr::LocalGet(tmp_id)),
                            exclude_keys: static_keys.clone(),
                            computed_keys: computed_key_temps
                                .iter()
                                .map(|id| Expr::LocalGet(*id))
                                .collect(),
                        };
                        lower_pattern_binding_into(
                            ctx,
                            &rest.arg,
                            rest_source,
                            &PatternSource::Unnamed,
                            mutable,
                            is_var_decl,
                            result,
                        )?;
                        break; // Rest must be last
                    }
                }
            }
            Ok(())
        }
        ast::Pat::Rest(_) => {
            // Rest patterns should be handled by their enclosing Array/Object
            Err(anyhow!(
                "Rest pattern outside of array/object destructuring"
            ))
        }
        ast::Pat::Expr(_) => Err(anyhow!(
            "Expression patterns are not supported in binding destructuring"
        )),
        ast::Pat::Invalid(_) => Err(anyhow!("Invalid binding pattern")),
    }
}

#[cfg(test)]
mod iterator_close_tests {
    use super::*;

    #[test]
    fn iterator_step_failure_marks_done_before_next() {
        let source = r#"function iter(): any { return null; } const [x = missing()] = iter();"#;
        let parsed = perry_parser::parse_typescript(source, "destruct_close.ts").unwrap();
        let hir = crate::lower_module(&parsed, "destruct_close", "destruct_close.ts").unwrap();
        fn check(stmts: &[Stmt]) -> bool {
            for stmt in stmts {
                match stmt {
                    Stmt::If {
                        then_branch,
                        else_branch,
                        ..
                    } => {
                        if let Some(branch) = else_branch {
                            let next = branch.iter().position(|s| {
                                let Stmt::Let {
                                    init: Some(init), ..
                                } = s
                                else {
                                    return false;
                                };
                                let protocol = match init {
                                    Expr::Conditional { then_expr, .. } => then_expr.as_ref(),
                                    init => init,
                                };
                                matches!(protocol, Expr::NativeMethodCall { method, .. }
                                    if method == "iteratorStep")
                            });
                            if let Some(next) = next {
                                assert!(next > 0, "IteratorNext must be preceded by marking done");
                                assert!(matches!(&branch[next - 1],
                                    Stmt::Expr(Expr::LocalSet(_, value)) if matches!(**value, Expr::Bool(true))));
                                if let Stmt::If {
                                    else_branch: Some(value_body),
                                    ..
                                } = branch.last().unwrap()
                                {
                                    assert!(matches!(value_body.last().unwrap(),
                                        Stmt::Expr(Expr::LocalSet(_, value)) if matches!(**value, Expr::Bool(false))));
                                } else {
                                    panic!("expected value branch");
                                }
                                return true;
                            }
                            if check(branch) {
                                return true;
                            }
                        }
                        if check(then_branch) {
                            return true;
                        }
                    }
                    Stmt::Try { body, .. } => {
                        if check(body) {
                            return true;
                        }
                    }
                    _ => {}
                }
            }
            false
        }
        assert!(check(&hir.init), "test must reach the iterator pull branch");
    }
    #[test]
    fn iterator_rest_failure_is_already_done() {
        let source = r#"function iter(): any { return null; } const [{x}, ...rest] = iter();"#;
        let parsed = perry_parser::parse_typescript(source, "rest_close.ts").unwrap();
        let hir = crate::lower_module(&parsed, "rest_close", "rest_close.ts").unwrap();
        let body = match hir
            .init
            .iter()
            .find(|s| matches!(s, Stmt::Try { .. }))
            .unwrap()
        {
            Stmt::Try { body, .. } => body,
            _ => unreachable!(),
        };
        let rest = body
            .iter()
            .position(|s| {
                matches!(s,
                    Stmt::Let { init: Some(Expr::NativeMethodCall { method, .. }), .. }
                    if method == "iteratorRestToArray"
                ) || matches!(
                    s,
                    Stmt::Let {
                        init: Some(Expr::Array(_, _)),
                        ..
                    }
                )
            })
            .unwrap();
        let done_id = match &body[rest - 1] {
            Stmt::Expr(Expr::LocalSet(id, value)) if matches!(**value, Expr::Bool(true)) => *id,
            _ => panic!("draining must mark done before any iterator step"),
        };
        if matches!(
            &body[rest],
            Stmt::Let {
                init: Some(Expr::Array(_, _)),
                ..
            }
        ) {
            assert!(
                matches!(&body[rest + 2], Stmt::If {
                condition: Expr::Compare { op: CompareOp::Eq, left, right, .. }, ..
            } if matches!(left.as_ref(), Expr::LocalGet(id) if *id != done_id)
                && matches!(right.as_ref(), Expr::Bool(true))),
                "drain must test the saved pre-drain done bit"
            );
        }
        if let Stmt::Let {
            init: Some(Expr::NativeMethodCall { args, .. }),
            ..
        } = &body[rest]
        {
            assert!(
                matches!(args[2], Expr::LocalGet(id) if id != done_id),
                "rest must receive the saved pre-drain done bit"
            );
        }
    }
}

#[cfg(test)]
mod record_control_tests {
    use super::*;
    #[test]
    fn iterator_step_control_uses_its_constructed_boolean_and_single_publication() {
        let mut ctx = LoweringContext::new("record_control");
        let stmts = iterator_next_value_stmts(&mut ctx, 1, 2, 3, 4, false, true, 0);
        let Stmt::If {
            condition,
            else_branch: Some(pull),
            ..
        } = &stmts[0]
        else {
            panic!()
        };
        assert!(
            matches!(condition, Expr::Compare { op: CompareOp::Eq, right, .. }
            if matches!(right.as_ref(), Expr::Bool(true)))
        );
        let Stmt::If {
            condition,
            else_branch: Some(success),
            ..
        } = &pull[1]
        else {
            panic!()
        };
        assert!(
            matches!(condition, Expr::Compare { op: CompareOp::Eq, right, .. }
            if matches!(right.as_ref(), Expr::Bool(true)))
        );
        assert!(success.is_empty(), "step publishes its output exactly once");
    }
}
