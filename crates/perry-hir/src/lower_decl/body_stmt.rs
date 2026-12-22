use crate::types::{LocalId, Type};
use anyhow::{anyhow, Result};
use swc_common::Spanned;
use swc_ecma_ast as ast;

use crate::analysis::*;
use crate::destructuring::*;
use crate::ir::*;
use crate::lower::{
    collect_for_of_pattern_leaves, dead_zone, emit_for_of_pattern_binding,
    labeled_body_targets_loop, lower_expr, LoweringContext,
};
use crate::lower_patterns::*;

use super::*;

mod class_self_binding;
mod class_stmt;
mod for_await;
mod for_in;
mod for_of;
mod for_stmt;
pub(crate) mod gen_capture_scan;
mod nested_fn_decl;

use gen_capture_scan::nested_generator_references_outer_locals;

const BODY_STMT_STACK_RED_ZONE: usize = 512 * 1024;
const BODY_STMT_STACK_SEGMENT: usize = 2 * 1024 * 1024;

// Keep the property-hoist pass and its large `Stmt`/`Expr` return place out of
// recursive `lower_body_stmt` frames. At the unoptimized test profile, adding
// those temporaries to the monolithic lowering function exhausted Rust's
// default 2 MiB test-thread stack while compiling an unrelated dependency
// graph (#9194). The call boundary is intentional, including in optimized
// compiler builds.
#[inline(never)]
pub(crate) fn finish_for_with_property_array_hoist(
    ctx: &mut LoweringContext,
    init: Option<Box<Stmt>>,
    condition: Option<Expr>,
    update: Option<Expr>,
    body: Vec<Stmt>,
) -> Vec<Stmt> {
    if let Some((hoist, new_condition, new_body)) = condition.as_ref().and_then(|cond| {
        crate::lower::property_array_hoist::hoist_loop_invariant_property_array(
            ctx,
            cond,
            update.as_ref(),
            &body,
        )
    }) {
        return vec![
            hoist,
            Stmt::For {
                init,
                condition: Some(new_condition),
                update,
                body: new_body,
            },
        ];
    }

    vec![Stmt::For {
        init,
        condition,
        update,
        body,
    }]
}

/// Lower one statement while keeping the large debug-only lowering frame off
/// a nearly exhausted caller stack. `lower_body_stmt_impl` is intentionally a
/// separate non-inlined function: the unoptimized frame is large enough that
/// a handful of ordinary nested blocks can overflow Rust's default 2 MiB test
/// thread before expression lowering gets a chance to grow the stack (#9196).
pub fn lower_body_stmt(ctx: &mut LoweringContext, stmt: &ast::Stmt) -> Result<Vec<Stmt>> {
    stacker::maybe_grow(BODY_STMT_STACK_RED_ZONE, BODY_STMT_STACK_SEGMENT, || {
        // #12663: a loop/switch is the target of unlabeled jumps inside it;
        // one that crosses a labeled block names it by a synthetic label.
        let Some(kind) = crate::lower::jump_frame_kind(stmt) else {
            dead_zone::before_statement(ctx, stmt);
            let lowered = lower_body_stmt_impl(ctx, stmt);
            dead_zone::after_statement(ctx, stmt);
            return lowered;
        };
        let head = dead_zone::enter_loop_head(ctx, stmt);
        let depth = ctx.push_jump_frame(kind, Some(stmt));
        let lowered = lower_body_stmt_impl(ctx, stmt);
        let label = ctx.pop_jump_frame(depth);
        let mut lowered = lowered?;
        dead_zone::leave(ctx, head, &mut lowered);
        if let Some(label) = label {
            crate::lower::label_lowered_loop(&mut lowered, label);
        }
        Ok(lowered)
    })
}

#[inline(never)]
fn lower_body_stmt_impl(ctx: &mut LoweringContext, stmt: &ast::Stmt) -> Result<Vec<Stmt>> {
    let mut result = Vec::new();

    match stmt {
        ast::Stmt::Return(ret) => {
            let value = ret.arg.as_ref().map(|e| lower_expr(ctx, e)).transpose()?;
            result.push(Stmt::Return(value, ret.span.lo.0));
        }
        ast::Stmt::If(if_stmt) => {
            result.extend(predeclare_implicit_assignment_targets(ctx, &if_stmt.test));
            // #2277: `typeof x === "string"` narrowing — see typeof_narrow.rs.
            let stmt =
                typeof_narrow::lower_if_with_narrowing(ctx, if_stmt, lower_control_body_stmt)?;
            result.push(stmt);
        }
        ast::Stmt::Block(block) => {
            // Bare block: introduce a lexical scope so let/const shadow
            // without leaking into the enclosing scope.
            result.push(lower_bare_block_stmt(ctx, block)?);
        }
        ast::Stmt::Expr(expr_stmt) => {
            result.extend(predeclare_implicit_assignment_targets(ctx, &expr_stmt.expr));
            // Check if this is a destructuring assignment that needs special handling
            let maybe_assign = match expr_stmt.expr.as_ref() {
                ast::Expr::Assign(assign) => Some(assign),
                ast::Expr::Paren(paren) => match paren.expr.as_ref() {
                    ast::Expr::Assign(assign) => Some(assign),
                    _ => None,
                },
                _ => None,
            };
            if let Some(assign) = maybe_assign {
                if let ast::AssignTarget::Pat(pat) = &assign.left {
                    // This is a destructuring assignment at statement level
                    // We can emit proper Let statements for temporaries
                    let stmts = lower_destructuring_assignment_stmt(ctx, pat, &assign.right)?;
                    result.extend(stmts);
                    return Ok(result);
                }
                // #6071: compound member/index assignment — spill base + computed
                // key into Let temps so each is evaluated exactly once.
                if let Some(stmts) =
                    crate::lower::expr_assign::hoist_compound_member_assign(ctx, assign)?
                {
                    result.extend(stmts);
                    return Ok(result);
                }
            }
            let expr = lower_expr(ctx, &expr_stmt.expr)?;
            if matches!(
                &expr,
                Expr::SyntaxErrorNew(msg, _)
                    if matches!(msg.as_ref(), Expr::String(s) if s.starts_with("eval var declaration conflicts with"))
            ) {
                result.push(Stmt::Throw(expr));
            } else {
                result.push(Stmt::Expr(expr));
            }
        }
        ast::Stmt::Decl(ast::Decl::Var(var_decl)) => {
            let mutable = var_decl.kind != ast::VarDeclKind::Const;
            let is_var = var_decl.kind == ast::VarDeclKind::Var;
            for decl in &var_decl.decls {
                // #10363: an ambient declarator binds nothing (see `ambient`).
                if crate::lower::ambient::declarator_binds_nothing(var_decl, decl) {
                    crate::lower::ambient::note_ambient_globals(ctx, decl);
                    continue;
                }
                // Record chained-assignment class self-aliases (`let Logger =
                // Logger_1 = class …`) so the self-reference isn't captured (see
                // `synthesize_class_captures`). Function / CJS-module body path.
                crate::lower::record_chained_class_self_aliases(ctx, decl);
                let stmts = lower_var_decl_with_destructuring(ctx, decl, mutable, is_var)?;
                // `var` is function-scoped: mark each defined local so
                // `pop_block_scope` preserves it when leaving an inner block.
                if is_var {
                    for s in &stmts {
                        if let Stmt::Let { id, .. } = s {
                            ctx.var_hoisted_ids.insert(*id);
                        }
                    }
                }
                // Issue #769 — mirror the class-tagging that
                // `lower::lower_stmt` does for top-level var decls,
                // but inside closure bodies (function-body path).
                // `const req = http.request(...)` declared inside a
                // callback like `server.listen(port, () => { ... })`
                // wouldn't otherwise be tagged as ClientRequest, so
                // `req.on/.end/...` would fall through and dispatch as
                // a generic property-call — never reaching
                // `js_http_client_request_end`. Mirrors the equivalent
                // arm for `net.createConnection` / `net.connect` /
                // `tls.connect` / `new net.Socket()`.
                for s in &stmts {
                    if let Stmt::Let {
                        name,
                        init:
                            Some(Expr::NativeMethodCall {
                                module: mod_name,
                                method,
                                object: None,
                                ..
                            }),
                        ..
                    } = s
                    {
                        let native_class = match (mod_name.as_str(), method.as_str()) {
                            ("net", "createConnection" | "connect") => Some(("net", "Socket")),
                            ("tls", "connect") => Some(("net", "Socket")),
                            ("tls", "createServer" | "Server") => Some(("tls", "Server")),
                            ("net", "Socket") => Some(("net", "Socket")),
                            ("net", "Server") => Some(("net", "Server")),
                            ("net", "BlockList") => Some(("net", "BlockList")),
                            ("net", "SocketAddress") => Some(("net", "SocketAddress")),
                            ("readline", "createInterface") => Some(("readline", "Interface")),
                            _ => None,
                        };
                        if let Some((m, c)) = native_class {
                            ctx.register_native_instance(
                                name.clone(),
                                m.to_string(),
                                c.to_string(),
                            );
                        }
                        let client_class = match (mod_name.as_str(), method.as_str()) {
                            ("http", "request" | "get") => Some("ClientRequest"),
                            ("https", "request" | "get") => Some("ClientRequest"),
                            _ => None,
                        };
                        if let Some(cn) = client_class {
                            ctx.register_native_instance(
                                name.clone(),
                                "http".to_string(),
                                cn.to_string(),
                            );
                        }
                    }
                    // Issue #1123 followup — mirror the top-level
                    // `Expr::NetCreateServer` registration in lower.rs
                    // for the inside-function case. Without this,
                    // `function main() { const s = createServer(...);
                    // s.listen(port, cb); }` would have `s` unregistered
                    // and `s.listen` would fall through dispatch.
                    if let Stmt::Let {
                        name,
                        init: Some(Expr::NetCreateServer { .. }),
                        ..
                    } = s
                    {
                        ctx.register_native_instance(
                            name.clone(),
                            "net".to_string(),
                            "Server".to_string(),
                        );
                    }
                }
                result.extend(stmts);
            }
        }
        ast::Stmt::Decl(ast::Decl::Using(using_decl)) => {
            // `using` / `await using` — lower as const bindings.
            for decl in &using_decl.decls {
                let stmts = lower_var_decl_with_destructuring(ctx, decl, false, false)?;
                result.extend(stmts);
            }
        }
        ast::Stmt::Decl(ast::Decl::Class(class_decl)) => {
            return class_stmt::lower_class_decl_stmt(ctx, stmt, class_decl)
        }
        ast::Stmt::Decl(ast::Decl::Fn(fn_decl)) => {
            // Inner function declarations are compiled as closures and assigned to local variables.
            // NESTED **generator** declarations (`function*` / `async
            // function*`) need the generator-state-machine transform. Two routes:
            //
            //   (a) DEFAULT: hoist it to a top-level `Function` in
            //       `hir.functions` (via `lower_fn_decl` + `pending_functions`)
            //       and bind the local to a `FuncRef` so the for-of /
            //       Array.fromAsync iterator path detects it via
            //       `generator_func_names`. This is the historical path; it
            //       works for generators that are NOT referenced before their
            //       own declaration by a sibling (the `FuncRef` name binding is
            //       registered while lowering this declaration, too late for an
            //       earlier sibling's reference).
            //
            //   (b) The generator REFERENCES outer-scope free variables (e.g. a
            //       `function* lexer()` nested in a CJS-wrap IIFE that reads
            //       module-scope `SIMPLE_TOKENS`/`ID_START`) OR is referenced by
            //       an EARLIER sibling in the same enclosing body (e.g.
            //       path-to-regexp's `pathToRegexp` calls `flatten`, declared
            //       below it, inside the CJS-wrap IIFE). The top-level `Function`
            //       has no capture environment — free vars forward into the
            //       step closures as nullish (`Cannot convert undefined or null
            //       to object`), and an earlier sibling's forward reference falls
            //       through to a `globalThis` read (`ReferenceError: <name> is
            //       not defined`). Lower it as a generator `Expr::Closure`
            //       instead (via `lower_nested_fn_decl`, which computes the real
            //       `captures` and emits a hoisted `Stmt::Let { init: Closure }`
            //       that the IIFE/fn-body hoisting moves ahead of executable
            //       statements). The closure-aware generator transform
            //       (`transform_generator_closures_in_stmts`) threads the
            //       captures — including a boxed self-capture for recursion —
            //       into the step closures. Register the name in
            //       `generator_func_names` so iteration still detects it.
            if fn_decl.function.body.is_some() && fn_decl.function.is_generator {
                let func_name = fn_decl.ident.sym.to_string();
                let use_closure_path =
                    nested_generator_references_outer_locals(ctx, &fn_decl.function, &func_name)
                        || ctx.nested_generator_forward_referenced.contains(&func_name);
                if use_closure_path {
                    if ctx.lookup_local(&func_name).is_none() {
                        ctx.define_local(func_name.clone(), Type::Any);
                    }
                    ctx.generator_func_names.insert(func_name.clone());
                    if fn_decl.function.is_async {
                        ctx.async_generator_func_names.insert(func_name.clone());
                    }
                    nested_fn_decl::lower_nested_fn_decl(ctx, fn_decl, &mut result)?;
                    return Ok(result);
                }
                let func = lower_fn_decl(ctx, fn_decl)?;
                let func_id = func.id;
                ctx.register_func(func_name.clone(), func_id);
                ctx.pending_functions.push(func);
                // Also bind the local name so a downstream `LocalGet(name)`
                // resolves to the FuncRef. We use a Let with `init: Some(FuncRef)`
                // so existing code that does `let it = gen()` lowers via
                // the LocalGet path → FuncRef → known generator name.
                let local_id = ctx
                    .lookup_local(&func_name)
                    .unwrap_or_else(|| ctx.define_local(func_name.clone(), Type::Any));
                ctx.function_valued_locals.insert(local_id);
                result.push(Stmt::Let {
                    lexical: false,
                    byte_offset: stmt.span().lo.0,
                    id: local_id,
                    name: func_name,
                    ty: Type::Any,
                    init: Some(Expr::FuncRef(func_id)),
                    mutable: false,
                });
                return Ok(result);
            }
            if fn_decl.function.body.is_some() {
                nested_fn_decl::lower_nested_fn_decl(ctx, fn_decl, &mut result)?;
            }
        }
        ast::Stmt::While(while_stmt) => {
            let condition = lower_expr(ctx, &while_stmt.test)?;
            // While body introduces its own lexical scope.
            let body = if matches!(*while_stmt.body, ast::Stmt::Block(_)) {
                lower_control_body_stmt(ctx, &while_stmt.body)?
            } else {
                let mark = ctx.push_block_scope();
                let stmts = lower_control_body_stmt(ctx, &while_stmt.body)?;
                ctx.pop_block_scope(mark);
                stmts
            };
            result.push(Stmt::While { condition, body });
        }
        ast::Stmt::DoWhile(do_while_stmt) => {
            let body = lower_control_body_stmt(ctx, &do_while_stmt.body)?;
            let condition = lower_expr(ctx, &do_while_stmt.test)?;
            result.push(Stmt::DoWhile { body, condition });
        }
        ast::Stmt::Labeled(labeled_stmt) => {
            let label = labeled_stmt.label.sym.to_string();
            // #2383 + #5247: a labeled *non-loop* statement — a block
            // (`a: { ... break a; ... }`, heavily used by minified React), or an
            // `if` (`a: if (...) { ... break a; ... }`, emitted by minified
            // bignumber.js / ajv), or a `switch`/expression statement — exits via
            // `break a`. It is NOT a loop, so the loop-based labeled-break codegen
            // has nothing to bind the label to. Desugar any labeled non-loop to a
            // labeled run-once do-while: `a: do { ... } while (false)`. The
            // do-while's exit block becomes the labeled-break target, the body runs
            // exactly once, and `while (false)` falls straight through, including
            // when the `break a` fires from inside a *nested* loop in the body.
            // `continue a` against a non-loop label is a JS early SyntaxError, so it
            // never reaches here. Labeled LOOPS skip this and keep the label bound
            // to the loop itself, so `continue a` targets the loop.
            //
            // #5247: a label chain ending in a loop (`outer: inner: for (...)`) is
            // a loop label too — unwrap nested `Labeled` bodies so the outer label
            // binds to the real loop and `continue outer` targets it, rather than
            // desugaring `outer` to a run-once do-while.
            let body_is_loop = labeled_body_targets_loop(&labeled_stmt.body);
            if !body_is_loop {
                // #12663: the run-once do-while is a target of `break label`
                // only; unlabeled jumps inside bind past it (jump_targets.rs).
                let depth = ctx.push_jump_frame(crate::lower::JumpFrameKind::LabeledBlock, None);
                let body = if let ast::Stmt::Block(block) = &*labeled_stmt.body {
                    lower_block_stmt_scoped(ctx, block)
                } else {
                    lower_body_stmt(ctx, &labeled_stmt.body)
                };
                let _ = ctx.pop_jump_frame(depth);
                let body = body?;
                result.push(Stmt::Labeled {
                    label,
                    body: Box::new(Stmt::DoWhile {
                        body,
                        condition: Expr::Bool(false),
                    }),
                });
                return Ok(result);
            }
            let label_scope = ctx.iterator_loop_labels.len();
            crate::lower::record_iterator_loop_label(ctx, &labeled_stmt.body, &label);
            let mut inner = lower_body_stmt(ctx, &labeled_stmt.body)?;
            ctx.iterator_loop_labels.truncate(label_scope);
            // Preceding statements (hoisted lets of a for-of/for-in desugar)
            // stay before the labeled loop.
            crate::lower::label_lowered_loop(&mut inner, label);
            result.extend(inner);
        }
        ast::Stmt::Break(break_stmt) => {
            if let Some(ref label) = break_stmt.label {
                result.push(Stmt::LabeledBreak(label.sym.to_string()));
            } else {
                result.push(ctx.lower_unlabeled_break());
            }
        }
        ast::Stmt::Continue(continue_stmt) => {
            if let Some(ref label) = continue_stmt.label {
                result.push(Stmt::LabeledContinue(label.sym.to_string()));
            } else {
                result.push(ctx.lower_unlabeled_continue());
            }
        }
        ast::Stmt::For(for_stmt) => return for_stmt::lower_for_stmt(ctx, stmt, for_stmt),
        ast::Stmt::Try(try_stmt) => {
            // try body is its own lexical scope
            let previous_optional_require_try_depth = ctx.optional_require_try_depth;
            ctx.optional_require_try_depth = previous_optional_require_try_depth.saturating_add(1);
            let body_result = lower_block_stmt_scoped(ctx, &try_stmt.block);
            ctx.optional_require_try_depth = previous_optional_require_try_depth;
            let body = body_result?;

            // Lower catch clause (if present)
            let catch = if let Some(ref catch_clause) = try_stmt.handler {
                let scope_mark = ctx.enter_catch_scope();

                // Lower catch parameter (if present)
                let mut binding_stmts: Vec<Stmt> = Vec::new();
                let param = if let Some(ref pat) = catch_clause.param {
                    let param_name = get_pat_name(pat)?;
                    let param_id = if matches!(pat, ast::Pat::Ident(_)) {
                        ctx.define_local_spanned(param_name.clone(), Type::Any, pat.span())
                    } else {
                        ctx.define_local(param_name.clone(), Type::Any)
                    };
                    ctx.shadow_native_instance_if_present(&param_name);
                    ctx.shadow_native_module_if_present(&param_name);
                    // Destructured catch binding — `catch ([a, b = d()])` /
                    // `catch ({ message })`: bind the pattern leaves off the
                    // exception value before the user body runs.
                    if !matches!(pat, ast::Pat::Ident(_)) {
                        let mut leaves = Vec::new();
                        collect_for_of_pattern_leaves(ctx, pat, &mut leaves);
                        let mut idx = 0usize;
                        emit_for_of_pattern_binding(
                            ctx,
                            pat,
                            Expr::LocalGet(param_id),
                            &leaves,
                            &mut idx,
                            &mut binding_stmts,
                        )?;
                    }
                    Some((param_id, param_name))
                } else {
                    None
                };

                // Annex B.3.4: a `var <name>` declarator in the catch block
                // writes a simple catch parameter of that name, not the
                // function's `var` binding (`var_declarator_target`). The
                // same scope the module-level `try` lowering keeps.
                let catch_scope = match (&param, &catch_clause.param) {
                    (Some((_, pname)), Some(ast::Pat::Ident(_))) => {
                        Some(std::collections::HashSet::from([pname.clone()]))
                    }
                    _ => None,
                };
                let pushed_catch_scope = catch_scope.is_some();
                if let Some(set) = catch_scope {
                    ctx.catch_param_scopes.push(set);
                }
                // Lower catch body
                let catch_body = lower_block_stmt(ctx, &catch_clause.body);
                if pushed_catch_scope {
                    ctx.catch_param_scopes.pop();
                }
                let mut catch_body = catch_body?;
                for (i, stmt) in binding_stmts.into_iter().enumerate() {
                    catch_body.insert(i, stmt);
                }

                ctx.exit_scope(scope_mark);

                Some(CatchClause {
                    param,
                    body: catch_body,
                })
            } else {
                None
            };

            // finally block is its own lexical scope
            let finally = if let Some(ref finally_block) = try_stmt.finalizer {
                Some(lower_block_stmt_scoped(ctx, finally_block)?)
            } else {
                None
            };

            result.push(Stmt::Try {
                byte_offset: try_stmt.span.lo.0,
                body,
                catch,
                finally,
                forof_completion: None,
            });
        }
        ast::Stmt::Throw(throw_stmt) => {
            let expr = lower_expr(ctx, &throw_stmt.arg)?;
            result.push(Stmt::Throw(expr));
        }
        ast::Stmt::Switch(switch_stmt) => {
            let mut discriminant = lower_expr(ctx, &switch_stmt.discriminant)?;
            let interfaces =
                enter_interface_scope(ctx, switch_stmt.cases.iter().flat_map(|case| &case.cons))?;
            let mut cases = Vec::new();
            let switch_scope_mark = ctx.push_block_scope();
            // Case statement-lists share the switch's block scope without
            // being a `BlockStmt`, so they don't pass through
            // `lower_block_stmt` — re-bind their pre-registered
            // forward-captured lets here (all cases up front: one scope), and
            // (#9466) disambiguate the `class` declarations they hold for the
            // same reason. Every case shares ONE lexical scope, so they take
            // one shared scope key: a second case re-declaring the name is a
            // redeclaration, not a shadow.
            let mut saved_class_renames = Vec::new();
            let mut saved_forward_classes = Vec::new();
            let mut tdz_boxes = Vec::new();
            crate::lower_decl::register_switch_case_tdz_lets(ctx, &switch_stmt.cases);
            for case in &switch_stmt.cases {
                tdz_boxes.extend(crate::lower_decl::rebind_nested_forward_scope_lets(
                    ctx, &case.cons,
                ));
                saved_class_renames.extend(crate::lower_decl::enter_class_rename_scope(
                    ctx,
                    switch_stmt.span.lo.0,
                    &case.cons,
                ));
                saved_forward_classes.extend(crate::lower_decl::enter_forward_class_scope(
                    ctx, &case.cons,
                ));
            }

            let zone = dead_zone::enter(ctx, dead_zone::case_items(&switch_stmt.cases));
            for case in &switch_stmt.cases {
                let test = case.test.as_ref().map(|e| lower_expr(ctx, e)).transpose()?;

                let mut body = Vec::new();
                for stmt in &case.cons {
                    body.extend(lower_body_stmt(ctx, stmt)?);
                }

                cases.push(SwitchCase { test, body });
            }

            dead_zone::leave_switch(ctx, zone, &mut cases);
            crate::lower_decl::exit_forward_class_scope(ctx, saved_forward_classes);
            crate::lower_decl::exit_class_rename_scope(ctx, saved_class_renames);
            exit_interface_scope(ctx, interfaces);
            ctx.pop_block_scope(switch_scope_mark);

            if !tdz_boxes.is_empty() {
                // Evaluate the discriminant before entering the case block.
                // All cases share one environment, including fallthrough.
                let id = ctx.fresh_local();
                result.push(Stmt::Let {
                    lexical: false,
                    byte_offset: stmt.span().lo.0,
                    id,
                    name: "__switch_discriminant".into(),
                    ty: Type::Any,
                    mutable: false,
                    init: Some(discriminant),
                });
                result.push(Stmt::PreallocateTdzBoxes(tdz_boxes));
                discriminant = Expr::LocalGet(id);
            }
            result.push(Stmt::Switch {
                byte_offset: switch_stmt.span.lo.0,
                discriminant,
                cases,
            });
        }
        ast::Stmt::ForOf(for_of_stmt) => return for_of::lower_for_of_stmt(ctx, stmt, for_of_stmt),
        ast::Stmt::ForIn(for_in_stmt) => return for_in::lower_for_in_stmt(ctx, stmt, for_in_stmt),
        // Empty statement (`;`) — nothing to lower.
        ast::Stmt::Empty(_) => {}
        // `debugger;` is a no-op in AOT compilation.
        ast::Stmt::Debugger(_) => {}
        // Type-only declarations emit no runtime statements. Interfaces were
        // registered at scope entry, before any uses (including forward uses).
        ast::Stmt::Decl(ast::Decl::TsInterface(_)) | ast::Stmt::Decl(ast::Decl::TsTypeAlias(_)) => {
        }
        // Body-local enum. Both the named (`E.M`) and computed (`E[k]`) member
        // paths are materialized inline from `ctx.lookup_enum` (see
        // lower/expr_member.rs), so they need only the registration. The enum
        // read as a value (`return E`) needs the object `enum_value_binding` emits.
        //
        // The one real hazard is a name collision: registration is by name, and
        // `lower_enum_decl` REUSES an existing registration's members when the
        // name is already taken. Two same-named enums with different members
        // (e.g. a local `enum Section` in two functions) would silently take the
        // first one's values. Detect that and keep the original hoist-it
        // diagnostic rather than miscompile.
        ast::Stmt::Decl(ast::Decl::TsEnum(enum_decl)) => {
            let name = enum_decl.id.sym.to_string();
            let members = compute_enum_members(enum_decl, ctx);
            if let Some((_, existing)) = ctx.lookup_enum(&name) {
                let same_value = |a: &EnumValue, b: &EnumValue| match (a, b) {
                    (EnumValue::Number(x), EnumValue::Number(y)) => x.to_bits() == y.to_bits(),
                    (EnumValue::String(x), EnumValue::String(y)) => x == y,
                    _ => false,
                };
                let identical = existing.len() == members.len()
                    && existing
                        .iter()
                        .zip(members.iter())
                        .all(|((en, ev), m)| *en == m.name && same_value(ev, &m.value));
                if !identical {
                    crate::lower_bail!(
                        enum_decl.span,
                        "enum `{}` conflicts with another enum of the same name; \
                         declare it at module scope under a unique name",
                        name
                    );
                }
            }
            let lowered = lower_enum_decl(ctx, enum_decl, false)?;
            if !enum_decl.declare {
                if let Some((_, bind)) = crate::lower_decl::enum_value_binding(
                    ctx,
                    &lowered.name,
                    false,
                    &lowered.members,
                    enum_decl,
                )? {
                    result.push(bind);
                }
            }
            // Only park it once — a function lowered more than once (or a
            // second identical declaration) must not duplicate the entry.
            if !ctx
                .pending_body_enums
                .iter()
                .any(|e| e.name == lowered.name)
            {
                ctx.pending_body_enums.push(lowered);
            }
        }
        ast::Stmt::Decl(ast::Decl::TsModule(ts_module)) => {
            crate::lower_bail!(
                ts_module.span,
                "namespace/module declared inside a function body is not supported; declare it at module scope"
            );
        }
        ast::Stmt::With(with_stmt) => {
            if ctx.current_strict_mode() || ctx.current_strict {
                crate::lower_bail!(
                    with_stmt.span,
                    "`with` statement is forbidden in strict mode"
                );
            }
            let env_id = ctx.define_local("__perry_with_env".to_string(), Type::Any);
            result.push(Stmt::Let {
                lexical: false,
                byte_offset: stmt.span().lo.0,
                id: env_id,
                name: format!("__perry_with_env_{}", env_id),
                ty: Type::Any,
                mutable: false,
                init: Some(lower_expr(ctx, &with_stmt.obj)?),
            });
            ctx.push_with_env(env_id);
            let body_result = lower_body_stmt(ctx, &with_stmt.body);
            ctx.pop_with_env();
            result.extend(body_result?);
            // #5579: a with-set fallback sloppy implicit is a MODULE-level
            // binding (`define_sloppy_implicit_global` marks it so), and its
            // HOLE-sentinel init is emitted at module scope by the
            // sloppy-implicit-globals hoist (lower_module_fn). Do NOT *also*
            // declare it as a function-LOCAL here: a local `Let` would shadow
            // the module slot inside this frame, so a fallback write that DOES
            // fire (the with-env lacks the name → the assignment creates a real
            // global, e.g. `with (o) { p5 = 'x5'; }` where `o` has no `p5`)
            // would land in the throwaway shadow and a later module-scope read
            // would miss it (S12.10_A1.2/A1.3 `p5`). Just clear the queue so the
            // pending ids don't leak into a sibling `with` body; the module
            // hoist owns the declaration. (Module-scope `with` keeps inserting
            // its own init in `lower::stmt`, where the slot IS the module slot.)
            ctx.pending_with_implicit_inits.clear();
        }
        // Final catch-all: any genuinely unexpected variant (e.g. a future
        // swc Stmt variant we haven't enumerated) bails instead of silently
        // dropping the statement. #853: `ast::Stmt` is `#[non_exhaustive]`
        // upstream — keep the catch-all even though current SWC variants
        // are covered.
        #[allow(unreachable_patterns)]
        other => {
            return Err(anyhow!(
                "lower_body_stmt: unhandled statement variant {:?}",
                std::mem::discriminant(other)
            ));
        }
    }

    Ok(result)
}

/// Scan AST statements for `return <ident>` where the ident is a native instance.
/// Registers the containing function in `func_return_native_instances` so callers
/// can track `const db = initDb()` as returning a native handle.
pub fn find_native_return_in_stmts(
    stmts: &[ast::Stmt],
    ctx: &mut LoweringContext,
    func_name: &str,
    ni_start: usize,
) {
    for stmt in stmts {
        match stmt {
            ast::Stmt::Return(ret_stmt) => {
                if let Some(ref arg) = ret_stmt.arg {
                    // `return createHook(...).enable()` (#11568): the same
                    // native instance a bound `return h` would carry.
                    if let Some((module, class)) =
                        crate::lower::native_factory::native_class_of_expr(ctx, arg)
                    {
                        ctx.push_func_return_native_instance((
                            func_name.to_string(),
                            module.to_string(),
                            class.to_string(),
                        ));
                        return;
                    }
                    if let ast::Expr::Ident(ident) = arg.as_ref() {
                        let var = ident.sym.as_ref();
                        for i in ni_start..ctx.native_instances.len() {
                            if ctx.native_instances[i].0 == var {
                                ctx.push_func_return_native_instance((
                                    func_name.to_string(),
                                    ctx.native_instances[i].1.clone(),
                                    ctx.native_instances[i].2.clone(),
                                ));
                                return;
                            }
                        }
                    }
                }
            }
            // Recurse into blocks that may contain returns
            ast::Stmt::Block(block) => {
                find_native_return_in_stmts(&block.stmts, ctx, func_name, ni_start);
            }
            ast::Stmt::If(if_stmt) => {
                if let ast::Stmt::Block(ref block) = *if_stmt.cons {
                    find_native_return_in_stmts(&block.stmts, ctx, func_name, ni_start);
                }
                if let Some(ref alt) = if_stmt.alt {
                    if let ast::Stmt::Block(ref block) = **alt {
                        find_native_return_in_stmts(&block.stmts, ctx, func_name, ni_start);
                    }
                }
            }
            ast::Stmt::Try(try_stmt) => {
                find_native_return_in_stmts(&try_stmt.block.stmts, ctx, func_name, ni_start);
                if let Some(ref handler) = try_stmt.handler {
                    find_native_return_in_stmts(&handler.body.stmts, ctx, func_name, ni_start);
                }
            }
            _ => {}
        }
        // Stop once registered (early return in Return arm handles the direct case;
        // check here for nested finds)
        if ctx
            .func_return_native_instances
            .iter()
            .any(|(n, _, _)| n == func_name)
        {
            return;
        }
    }
}
