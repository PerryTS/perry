use crate::types::{LocalId, Type};
use anyhow::{Result, bail};
use swc_ecma_ast as ast;

use crate::analysis::*;
use crate::destructuring::*;
use crate::ir::*;
use crate::lower::{LoweringContext, dead_zone};

use super::*;

pub(crate) mod block_fns;
mod closure_ident_scan;
mod early_reach;
mod forward_class_bindings;
mod head_var_capture;
#[cfg(test)]
mod hoisting_tests;
mod switch_case_tdz;
mod var_names;

use closure_ident_scan::{cic_expr, class_binding_reads_stmt, expr_reads, reads_class};
pub(crate) use closure_ident_scan::{cic_function, cic_pat, cic_stmt};
use early_reach::early_reached_classes;
pub(crate) use early_reach::early_reached_decls;
pub(crate) use forward_class_bindings::{
    hidden_name, is_hidden_pending_binding, take_forward_class_binding,
    with_pending_forward_class_bindings_hidden,
};
use forward_class_bindings::{last_class_declaration, mark_pending, read_before_declared};
pub(crate) use switch_case_tdz::register_switch_case_tdz_lets;
pub(crate) use var_names::{
    collect_annexb_block_fn_decl_names, collect_lexical_decl_names,
    collect_var_binding_names_from_pat, collect_var_binding_names_from_stmt,
};

fn lower_block_contents(ctx: &mut LoweringContext, stmts: &[ast::Stmt]) -> Result<Vec<Stmt>> {
    let interfaces = enter_interface_scope(ctx, stmts)?;
    let tdz_boxes = rebind_nested_forward_scope_lets(ctx, stmts);
    // #9466: `class` is block-scoped, so a `class X` here is a DISTINCT class
    // from any enclosing/prior `class X` and needs its own registration key.
    // This is the funnel every `{}`-shaped scope shares — bare block, `if` /
    // `else` branch, loop body, `try` / `catch` / `finally` — the same set
    // `rebind_nested_forward_scope_lets` documents. Bracketed so the alias dies
    // with the block.
    //
    // Keyed on each class's own offset: a FUNCTION body arrives here after
    // `lower_fn_body_block_stmt`'s Phase-1.5 scan already aliased this same
    // block, and the matching key makes this call a no-op rather than a second
    // alias — which would strand that function's end-of-body capture
    // re-registration on the now-stale key.
    let saved_class_renames = enter_class_rename_scope(ctx, stmts);
    let saved_forward_classes = enter_forward_class_scope(ctx, stmts);
    let lowered = lower_stmts_using_aware(ctx, stmts);
    exit_forward_class_scope(ctx, saved_forward_classes);
    exit_class_rename_scope(ctx, saved_class_renames);
    exit_interface_scope(ctx, interfaces);
    lowered.map(|mut body| {
        if !tdz_boxes.is_empty() {
            body.insert(0, Stmt::PreallocateTdzBoxes(tdz_boxes));
        }
        body
    })
}

/// Make the forward-captured `let`/`const` bindings that
/// [`pre_register_forward_captured_lets`] pre-registered for THIS nested block
/// scope name-visible for the duration of the block's lowering. Nested-scope
/// pre-registrations allocate a hidden id (no `ctx.locals` entry — see
/// `nested_forward_scope_ids`), so an earlier closure in the block resolves
/// the name only if we push the binding here, at scope entry. The entry is
/// dropped again when the enclosing `pop_block_scope` / `exit_scope` mark
/// unwinds, so the binding is visible exactly within its block — a same-named
/// `let` in a sibling block gets its own id/box, and references after the
/// block resolve to the outer binding (or stay global) as in Node.
/// Returns the cells to allocate at this scope's runtime entry. In particular,
/// a loop must allocate NEW cells on every entry, both to restart the TDZ and
/// to leave callbacks from previous iterations attached to their original cells.
///
/// Called from [`lower_block_stmt_scoped`] (every `{}`-shaped scope: block, `try` /
/// `catch` / `finally`, block-bodied `if` / loop / labeled bodies) and from
/// the two switch-case lowering arms (`lower/stmt.rs`, `lower_decl/
/// body_stmt.rs`), whose case statement-lists share the switch's block scope
/// without being a `BlockStmt`.
pub(crate) fn rebind_nested_forward_scope_lets(
    ctx: &mut LoweringContext,
    stmts: &[ast::Stmt],
) -> Vec<LocalId> {
    // Function bodies pre-scan their nested blocks so closures in those blocks
    // can capture the right cells. A block directly in module code has no
    // function-body owner to perform that scan, so discover this scope's
    // bindings here as well. Existing span registrations make this a no-op for
    // function-owned blocks.
    pre_register_forward_captured_lets_in_scope(ctx, stmts);
    let mut tdz_boxes = Vec::new();
    if ctx.lexical_forward_decls.is_empty() {
        return tdz_boxes;
    }
    for stmt in stmts {
        if let ast::Stmt::Decl(ast::Decl::Class(class_decl)) = stmt {
            if let Some(&id) = ctx.lexical_forward_decls.get(&class_decl.ident.span.lo.0) {
                if ctx.nested_forward_scope_ids.contains(&id) {
                    ctx.locals
                        .push((class_decl.ident.sym.to_string(), id, Type::Any));
                    tdz_boxes.push(id);
                }
            }
            continue;
        }
        let ast::Stmt::Decl(ast::Decl::Var(var_decl)) = stmt else {
            continue;
        };
        if !matches!(
            var_decl.kind,
            ast::VarDeclKind::Let | ast::VarDeclKind::Const
        ) {
            continue;
        }
        for decl in &var_decl.decls {
            let mut binding_idents: Vec<(String, u32)> = Vec::new();
            collect_pat_forward_idents(&decl.name, &mut binding_idents);
            for (name, span_lo) in binding_idents {
                if let Some(&id) = ctx.lexical_forward_decls.get(&span_lo) {
                    if ctx.nested_forward_scope_ids.contains(&id) {
                        ctx.locals.push((name, id, Type::Any));
                        tdz_boxes.push(id);
                    }
                }
            }
        }
    }
    tdz_boxes
}

fn pre_register_forward_captured_lets_in_scope(ctx: &mut LoweringContext, stmts: &[ast::Stmt]) {
    ctx.early_reached_decls.extend(early_reached_decls(stmts));
    let mut seen_closure_refs = hoisted_fn_decl_refs(stmts);
    let mut registered_here = std::collections::HashSet::new();
    // What the closures created so far read as a class binding (see
    // `forward_class_bindings`), as in `pre_register_forward_captured_lets`.
    let mut class_binding_refs = std::collections::HashSet::new();
    // The same with the members of the classes among them.
    let mut member_refs = std::collections::HashSet::new();
    let last_class = last_class_declaration(stmts);
    let early_classes = early_reached_classes(stmts);
    ctx.early_reached_decls.extend(&early_classes);
    for (index, stmt) in stmts.iter().enumerate() {
        if let ast::Stmt::Decl(ast::Decl::Class(class_decl)) = stmt {
            let span_lo = class_decl.ident.span.lo.0;
            if (early_classes.contains(&span_lo)
                || read_before_declared(ctx, class_decl, &class_binding_refs, &member_refs))
                && registered_here.insert(class_decl.ident.sym.to_string())
                && !ctx.lexical_forward_decls.contains_key(&span_lo)
            {
                let id = ctx.fresh_local();
                ctx.var_hoisted_ids.insert(id);
                ctx.tdz_forward_ids.insert(id);
                ctx.nested_forward_scope_ids.insert(id);
                ctx.lexical_forward_decls.insert(span_lo, id);
                mark_pending(ctx, id, class_decl);
            }
        }
        if let ast::Stmt::Decl(ast::Decl::Var(var_decl)) = stmt {
            if matches!(
                var_decl.kind,
                ast::VarDeclKind::Let | ast::VarDeclKind::Const
            ) {
                for decl in &var_decl.decls {
                    // A declarator's initializer may create a closure that
                    // captures that declarator or a later sibling declarator, and
                    // so may a default or a computed key of its pattern.
                    if let Some(init) = &decl.init {
                        cic_expr(init, false, &mut seen_closure_refs);
                    }
                    cic_pat(&decl.name, &mut seen_closure_refs);
                    if crate::lower::ambient::declarator_binds_nothing(var_decl, decl) {
                        continue;
                    }
                    let mut binding_idents = Vec::new();
                    collect_pat_forward_idents(&decl.name, &mut binding_idents);
                    for (name, span_lo) in binding_idents {
                        if !seen_closure_refs.contains(&name)
                            || registered_here.contains(&name)
                            || ctx.lexical_forward_decls.contains_key(&span_lo)
                        {
                            continue;
                        }
                        let id = ctx.fresh_local();
                        ctx.mark_forward_lexical(id, var_decl.kind, span_lo);
                        ctx.nested_forward_scope_ids.insert(id);
                        ctx.lexical_forward_decls.insert(span_lo, id);
                        registered_here.insert(name);
                    }
                }
            }
        }
        cic_stmt(stmt, false, &mut seen_closure_refs);
        class_binding_reads_stmt(stmt, &mut class_binding_refs);
        if index < last_class {
            cic_stmt(stmt, false, &mut member_refs);
        }
    }
}

/// Names read inside the function declarations of one scope. A function
/// declaration is hoisted: its closure exists from scope entry, before any
/// `let`/`const` of the scope is initialized, so every binding it reads is
/// forward-captured wherever the declaration sits in the text
/// (`try { g() } catch {} const b = 1; function g() { return b }` reads `b`
/// in its dead zone and throws a ReferenceError).
fn hoisted_fn_decl_refs(stmts: &[ast::Stmt]) -> std::collections::HashSet<String> {
    let mut refs = std::collections::HashSet::new();
    for stmt in stmts {
        if matches!(stmt, ast::Stmt::Decl(ast::Decl::Fn(_))) {
            cic_stmt(stmt, false, &mut refs);
        }
    }
    refs
}

/// Collect identifier names referenced INSIDE any closure (arrow / function
/// expression / nested function declaration / class member) within a statement
/// (`in_cl` = whether we are already inside a closure body).
///
/// Used by the Phase 1.6 forward `let`/`const` pre-registration in
/// `lower_fn_body_block_stmt` to box ONLY bindings a closure can actually
/// capture, rather than every top-level binding in a closure-containing body
/// (the latter regressed Next.js at scale — start-server's `initialize()`
/// exited after "Ready"). Over-collection is harmless (a collected name that
/// isn't a top-level `let`/`const` is simply ignored); under-collection on an
/// exotic AST node degrades to the pre-fix behavior for that one binding.
/// Collect every binding identifier (name + span low offset) introduced by a
/// declarator pattern, recursing through array / object destructuring. The span
/// keys `lexical_forward_decls` so the destructuring binding site reuses the
/// forward-pre-registered (boxed) local. Mirrors the binding sites in
/// `destructuring/pattern_binding.rs` (`Pat::Ident` leaf and the `{ key }`
/// shorthand `ObjectPatProp::Assign`).
/// Pre-register the top-level `let`/`const` bindings of a function body that
/// are FORWARD-captured — referenced by a closure (arrow / function expression
/// / nested function declaration) appearing EARLIER in the body than the
/// binding's declaration. Each such binding is defined as a boxed function-
/// scope local now (so the earlier closure resolves it to the local and
/// captures the live box) and span-keyed in `lexical_forward_decls` so the
/// declaration — including a destructuring leaf — reuses the same id. Returns
/// the function-scoped ids so the caller can prealloc their boxes at function
/// entry. Nested lexical ids are allocated at their own scope's entry by
/// `rebind_nested_forward_scope_lets`'s callers.
///
/// `body_entry_locals_len` is `ctx.locals.len()` captured before any of this
/// body's own locals were defined — anything at or above it is in THIS scope,
/// so a binding that shadows an outer name still gets a fresh local. Shared by
/// `lower_fn_body_block_stmt` (function declarations + arrows) and
/// `lower_fn_expr` (the cjs `const _cjs = (function(){…})()` wrapper, where the
/// `_export(exports, { X: () => X })` getter forward-captures a later `const {
/// X } = …`).
pub(crate) fn pre_register_forward_captured_lets(
    ctx: &mut LoweringContext,
    stmts: &[ast::Stmt],
    body_entry_locals_len: usize,
) -> Vec<LocalId> {
    let mut forward_boxed_ids: Vec<LocalId> = Vec::new();
    // Worklist of block statement-lists, each processed as its OWN
    // forward-capture scope. Nested block scopes (try / catch / finally / `{}`
    // / loop bodies / switch cases — including those behind non-block bodies
    // like `else if` chains, see `push_nested_block_stmt_lists`) are appended
    // so a closure created EARLIER in a nested block that references a
    // `let`/`const` declared LATER in that SAME nested block is pre-registered
    // too. Function-scoped boxes preallocate at function entry (Phase
    // 4/5); nested lexical boxes at their own block entry. Each declaration
    // reuses its id by span (`lexical_forward_decls`).
    //
    // The bool is `is_nested`: only the function-body top level (front entry)
    // defines its pre-registrations as name-visible function-scope locals.
    // Nested scopes allocate a HIDDEN id (`fresh_local`, tracked in
    // `nested_forward_scope_ids`) that `rebind_nested_forward_scope_lets`
    // makes name-visible exactly while its own block is being lowered.
    // Nested ids are not defined at function level: a same-named forward-captured `let`
    // in a later sibling block would share the earlier block's box, and a reference AFTER
    // the block would resolve to the block's box (or its TDZ sentinel).
    // Function-WIDE closure-referenced names, for the `var` branch below.
    // `var` bindings hoist to function scope, so a closure ANYWHERE in the
    // body (before or after, same scope or not) that references the name must
    // capture the live box — the per-scope ordered `seen_closure_refs` misses
    // e.g. `let cb = () => n; { var n = 5; } cb()` (closure at top level, var
    // in a nested block: the block's own seen-set never contains `n`).
    let mut fn_wide_closure_refs: std::collections::HashSet<String> =
        std::collections::HashSet::new();
    for stmt in stmts {
        cic_stmt(stmt, false, &mut fn_wide_closure_refs);
    }
    // A `var` declared in a loop head is that same one binding, which the head
    // writes each time it runs: a closure created before such a write
    // captures the cell made at entry (`head_var_capture`).
    for name in head_var_capture::head_vars_written_after_capture(stmts) {
        if let Some(id) = ctx.lookup_local(&name) {
            if !forward_boxed_ids.contains(&id) {
                ctx.var_hoisted_ids.insert(id);
                forward_boxed_ids.push(id);
            }
        }
    }
    let mut fwd_worklist: std::collections::VecDeque<(&[ast::Stmt], bool)> =
        std::collections::VecDeque::new();
    fwd_worklist.push_back((stmts, false));
    while let Some((scope_stmts, is_nested)) = fwd_worklist.pop_front() {
        for stmt in scope_stmts {
            push_nested_block_stmt_lists(stmt, &mut fwd_worklist);
        }
        ctx.early_reached_decls
            .extend(early_reached_decls(scope_stmts));
        let mut seen_closure_refs: std::collections::HashSet<String> =
            hoisted_fn_decl_refs(scope_stmts);
        // Names already pre-registered in THIS scope (a `let`/`const` name can
        // legally repeat only across scopes, but destructuring keeps this a
        // set rather than trusting the parser).
        let mut registered_here: std::collections::HashSet<String> =
            std::collections::HashSet::new();
        // What the closures created so far in this scope read as a class
        // binding (see `forward_class_bindings`).
        let mut class_binding_refs: std::collections::HashSet<String> =
            std::collections::HashSet::new();
        // The same with the members of the classes among them.
        let mut member_refs: std::collections::HashSet<String> = std::collections::HashSet::new();
        let last_class = last_class_declaration(scope_stmts);
        let early_classes = early_reached_classes(scope_stmts);
        ctx.early_reached_decls.extend(&early_classes);
        for (index, stmt) in scope_stmts.iter().enumerate() {
            if let ast::Stmt::Decl(ast::Decl::Class(class_decl)) = stmt {
                let name = class_decl.ident.sym.to_string();
                // A closure created EARLIER in this scope reads the class
                // through its binding: pre-register it like a forward
                // `let` (boxed, TDZ until the declaration runs).
                let span_lo = class_decl.ident.span.lo.0;
                if early_classes.contains(&span_lo)
                    || read_before_declared(ctx, class_decl, &class_binding_refs, &member_refs)
                {
                    if !registered_here.contains(&name)
                        && !ctx.lexical_forward_decls.contains_key(&span_lo)
                    {
                        if is_nested {
                            let id = ctx.fresh_local();
                            ctx.var_hoisted_ids.insert(id);
                            ctx.tdz_forward_ids.insert(id);
                            ctx.nested_forward_scope_ids.insert(id);
                            ctx.lexical_forward_decls.insert(span_lo, id);
                            mark_pending(ctx, id, class_decl);
                            registered_here.insert(name);
                        } else if ctx
                            .locals
                            .lookup_index_in_scope(&name, body_entry_locals_len)
                            .is_none()
                        {
                            let id = ctx.define_local(name.clone(), Type::Any);
                            ctx.var_hoisted_ids.insert(id);
                            ctx.tdz_forward_ids.insert(id);
                            forward_boxed_ids.push(id);
                            ctx.lexical_forward_decls.insert(span_lo, id);
                            mark_pending(ctx, id, class_decl);
                            registered_here.insert(name);
                        }
                    }
                }
            }
            if let ast::Stmt::Decl(ast::Decl::Var(var_decl)) = stmt {
                if matches!(
                    var_decl.kind,
                    ast::VarDeclKind::Let | ast::VarDeclKind::Const
                ) {
                    for decl in &var_decl.decls {
                        // A closure in a declarator's OWN initializer can
                        // reference the binding that declarator introduces:
                        //   `const off = ev.on(() => off())`
                        //   `const { unmount: O } = await render({ onDone: () => O() })`
                        // (claude-code's `install` subcommand, #9718). The
                        // closure body does not run until after initialization,
                        // so this is legal — node only has a TDZ window here.
                        // Record this declarator's closure refs BEFORE deciding
                        // whether its own bindings are forward-captured; doing
                        // it only afterwards (which is all the LATER-declarator
                        // case below needs) left the self-referential shape
                        // unregistered, so the reference fell through to
                        // `js_global_get_or_throw_unresolved` and threw
                        // `ReferenceError: <name> is not defined`.
                        //
                        // Recording early is a superset of recording late: later
                        // declarators of the same declaration still see these
                        // refs, which is what the intra-declaration case wants:
                        //   `let z = (w) => { … O … }, O = setTimeout(z, K);`
                        // (the minified `new Promise` executor shape — without
                        // it the `resolve` never fires and the awaiting caller
                        // hangs). Cross-statement forward-refs are handled by
                        // the trailing `cic_stmt`. A closure in a default or a
                        // computed key of the pattern reaches a later leaf the
                        // same way.
                        if let Some(init) = &decl.init {
                            cic_expr(init, false, &mut seen_closure_refs);
                        }
                        cic_pat(&decl.name, &mut seen_closure_refs);
                        // #10363: an ambient declarator binds nothing.
                        if crate::lower::ambient::declarator_binds_nothing(var_decl, decl) {
                            continue;
                        }
                        let mut binding_idents: Vec<(String, u32)> = Vec::new();
                        collect_pat_forward_idents(&decl.name, &mut binding_idents);
                        for (name, span_lo) in binding_idents {
                            if !seen_closure_refs.contains(&name) || registered_here.contains(&name)
                            {
                                continue;
                            }
                            if is_nested {
                                // Hidden id: name-visibility is scoped to the
                                // block via `rebind_nested_forward_scope_lets`.
                                let id = ctx.fresh_local();
                                ctx.mark_forward_lexical(id, var_decl.kind, span_lo);
                                ctx.nested_forward_scope_ids.insert(id);
                                ctx.lexical_forward_decls.insert(span_lo, id);
                                registered_here.insert(name);
                            } else {
                                let already_in_scope = ctx
                                    .locals
                                    .lookup_index_in_scope(&name, body_entry_locals_len)
                                    .is_some();
                                if !already_in_scope {
                                    let id = ctx.define_local(name.clone(), Type::Any);
                                    ctx.mark_forward_lexical(id, var_decl.kind, span_lo);
                                    forward_boxed_ids.push(id);
                                    ctx.lexical_forward_decls.insert(span_lo, id);
                                    registered_here.insert(name);
                                }
                            }
                        }
                    }
                } else {
                    // `var` bindings are already predefined + boxed by
                    // `predefine_var_bindings_in_function_body`, but their box is
                    // NOT in the prealloc set. A closure created EARLIER in the body
                    // that references a `var` declared LATER (`r.d(t,{x:()=>n.x});
                    // var n=r("…")` — the webpack ESM re-export shape in Next.js'
                    // react-server.node.js) must capture the *live* box, not a
                    // TAG_UNDEFINED snapshot. Add forward-captured `var` ids to the
                    // prealloc set so codegen allocates the box at function entry.
                    // Checked against the function-WIDE closure-ref set: `var`s
                    // hoist, so the capturing closure can live in a DIFFERENT
                    // (e.g. enclosing) scope than the `var` statement itself.
                    for decl in &var_decl.decls {
                        if crate::lower::ambient::declarator_binds_nothing(var_decl, decl) {
                            continue;
                        }
                        let mut binding_idents: Vec<(String, u32)> = Vec::new();
                        collect_pat_forward_idents(&decl.name, &mut binding_idents);
                        for (name, _span_lo) in binding_idents {
                            if !fn_wide_closure_refs.contains(&name) {
                                continue;
                            }
                            if let Some(id) = ctx.lookup_local(&name) {
                                if !forward_boxed_ids.contains(&id) {
                                    ctx.var_hoisted_ids.insert(id);
                                    forward_boxed_ids.push(id);
                                }
                            }
                        }
                    }
                }
            }
            // Record closures introduced by THIS statement for subsequent decls.
            cic_stmt(stmt, false, &mut seen_closure_refs);
            class_binding_reads_stmt(stmt, &mut class_binding_refs);
            if index < last_class {
                cic_stmt(stmt, false, &mut member_refs);
            }
        }
    }
    forward_boxed_ids
}

/// Append the statement lists of the block scopes nested in `stmt` (try /
/// catch / finally / plain `{}` / loop bodies / labeled body / switch cases)
/// to `worklist`, always as nested (`true`) scopes. Non-block single-statement
/// bodies are RECURSED into rather than skipped, so a block behind any chain
/// of wrappers is still found — `else if { … }`, `for (…) if (c) { … }`,
/// `label: while (x) try { … }` and the like. (A lexical declaration cannot
/// itself be a non-block body — `if (c) let x = 1` is a syntax error — so
/// recursing to find blocks is sufficient.) Deeper same-shape nesting is
/// reached transitively as each queued scope is itself scanned. Used by
/// [`pre_register_forward_captured_lets`] so forward-captured `let`/`const`
/// bindings inside nested blocks are pre-registered, not just those at the
/// function-body top level.
fn push_nested_block_stmt_lists<'a>(
    stmt: &'a ast::Stmt,
    worklist: &mut std::collections::VecDeque<(&'a [ast::Stmt], bool)>,
) {
    use ast::Stmt::*;
    match stmt {
        Block(b) => worklist.push_back((&b.stmts[..], true)),
        Try(t) => {
            worklist.push_back((&t.block.stmts[..], true));
            if let Some(h) = &t.handler {
                worklist.push_back((&h.body.stmts[..], true));
            }
            if let Some(f) = &t.finalizer {
                worklist.push_back((&f.stmts[..], true));
            }
        }
        If(i) => {
            push_nested_block_stmt_lists(&i.cons, worklist);
            if let Some(alt) = &i.alt {
                push_nested_block_stmt_lists(alt, worklist);
            }
        }
        For(f) => push_nested_block_stmt_lists(&f.body, worklist),
        ForIn(f) => push_nested_block_stmt_lists(&f.body, worklist),
        ForOf(f) => push_nested_block_stmt_lists(&f.body, worklist),
        While(w) => push_nested_block_stmt_lists(&w.body, worklist),
        DoWhile(w) => push_nested_block_stmt_lists(&w.body, worklist),
        Labeled(l) => push_nested_block_stmt_lists(&l.body, worklist),
        // Sloppy-mode `with (o) { … }` — a block-scoped `let` in the body is
        // nearer than the with-object's properties, so it forward-captures
        // like any other nested block (mirrors the `With` arm in `cic_stmt`).
        With(w) => push_nested_block_stmt_lists(&w.body, worklist),
        Switch(sw) => {
            for c in &sw.cases {
                worklist.push_back((&c.cons[..], true));
            }
        }
        _ => {}
    }
}

/// Whether evaluating `default` only makes a value, so that no closure of the
/// parameter list can run meanwhile.
fn only_makes_a_value(default: &ast::Expr) -> bool {
    match default {
        ast::Expr::Lit(_) | ast::Expr::Ident(_) | ast::Expr::Arrow(_) | ast::Expr::Fn(_) => true,
        ast::Expr::Paren(e) => only_makes_a_value(&e.expr),
        ast::Expr::TsAs(e) => only_makes_a_value(&e.expr),
        // `+`, `-` and `~` convert an object by its own methods.
        ast::Expr::Unary(e) => match e.op {
            ast::UnaryOp::Bang | ast::UnaryOp::TypeOf | ast::UnaryOp::Void => {
                only_makes_a_value(&e.arg)
            }
            _ => matches!(&*e.arg, ast::Expr::Lit(_)),
        },
        ast::Expr::Array(array) => array
            .elems
            .iter()
            .flatten()
            .all(|e| e.spread.is_none() && only_makes_a_value(&e.expr)),
        ast::Expr::Object(object) => object.props.is_empty(),
        _ => false,
    }
}

/// Give each parameter name that code of an earlier default can read its box
/// before any default runs: the parameters share one scope, and a read before
/// the name is bound is in its dead zone (10.2.11, 9.1.1.1.6). For a name of a
/// pattern that is any read (`(f = () => a, [a])`). A plain parameter needs the
/// box only when a closure that reads it can run by then (`(x = (() => b)(),
/// b)`): `default_guard` turns the direct reads into the throw. Returns the
/// boxes to allocate.
pub(crate) fn pre_register_forward_params(
    ctx: &mut LoweringContext,
    pats: &[&ast::Pat],
) -> Vec<LocalId> {
    fn leaf(
        ctx: &mut LoweringContext,
        name: &ast::Ident,
        reads: &std::collections::HashSet<String>,
        boxes: &mut Vec<LocalId>,
    ) {
        if reads.contains(name.sym.as_ref()) {
            let id = ctx.define_local(name.sym.to_string(), Type::Any);
            ctx.mark_forward_lexical(id, ast::VarDeclKind::Let, name.span.lo.0);
            ctx.lexical_forward_decls.insert(name.span.lo.0, id);
            boxes.push(id);
        }
    }
    fn walk(
        ctx: &mut LoweringContext,
        pat: &ast::Pat,
        top: bool,
        reads: &mut std::collections::HashSet<String>,
        boxes: &mut Vec<LocalId>,
    ) {
        match pat {
            ast::Pat::Ident(name) if !top => leaf(ctx, &name.id, reads, boxes),
            ast::Pat::Assign(assign) => {
                expr_reads(&assign.right, reads);
                walk(ctx, &assign.left, top, reads, boxes);
            }
            ast::Pat::Array(array) => {
                for element in array.elems.iter().flatten() {
                    walk(ctx, element, false, reads, boxes);
                }
            }
            ast::Pat::Object(object) => {
                for prop in &object.props {
                    match prop {
                        ast::ObjectPatProp::KeyValue(entry) => {
                            if let ast::PropName::Computed(key) = &entry.key {
                                expr_reads(&key.expr, reads);
                            }
                            walk(ctx, &entry.value, false, reads, boxes);
                        }
                        ast::ObjectPatProp::Assign(entry) => {
                            if let Some(default) = &entry.value {
                                expr_reads(default, reads);
                            }
                            leaf(ctx, &entry.key, reads, boxes);
                        }
                        ast::ObjectPatProp::Rest(rest) => walk(ctx, &rest.arg, false, reads, boxes),
                    }
                }
            }
            ast::Pat::Rest(rest) => walk(ctx, &rest.arg, top, reads, boxes),
            _ => {}
        }
    }
    let mut boxes = Vec::new();
    let mut reads = std::collections::HashSet::new();
    // The names the closures made so far read, and those of them that a closure
    // can have read already.
    let mut captured = std::collections::HashSet::new();
    let mut exposed = std::collections::HashSet::new();
    for pat in pats {
        walk(ctx, pat, true, &mut reads, &mut boxes);
        cic_pat(pat, &mut captured);
        let (target, inert) = match pat {
            ast::Pat::Assign(assign) => (&*assign.left, only_makes_a_value(&assign.right)),
            ast::Pat::Rest(rest) => (&*rest.arg, true),
            _ => (*pat, true),
        };
        let ast::Pat::Ident(name) = target else {
            exposed.extend(captured.drain());
            continue;
        };
        if !inert {
            exposed.extend(captured.drain());
        }
        if exposed.contains(name.id.sym.as_ref()) {
            if let Some(id) = ctx.lookup_local(name.id.sym.as_ref()) {
                ctx.mark_forward_lexical(id, ast::VarDeclKind::Let, name.id.span.lo.0);
                boxes.push(id);
            }
        }
    }
    boxes
}

pub(crate) fn collect_pat_forward_idents(pat: &ast::Pat, out: &mut Vec<(String, u32)>) {
    match pat {
        ast::Pat::Ident(i) => out.push((i.id.sym.to_string(), i.id.span.lo.0)),
        ast::Pat::Array(arr) => arr
            .elems
            .iter()
            .flatten()
            .for_each(|el| collect_pat_forward_idents(el, out)),
        ast::Pat::Object(o) => {
            for p in &o.props {
                match p {
                    ast::ObjectPatProp::KeyValue(kv) => collect_pat_forward_idents(&kv.value, out),
                    ast::ObjectPatProp::Assign(a) => {
                        out.push((a.key.sym.to_string(), a.key.span.lo.0))
                    }
                    ast::ObjectPatProp::Rest(r) => collect_pat_forward_idents(&r.arg, out),
                }
            }
        }
        ast::Pat::Assign(a) => collect_pat_forward_idents(&a.left, out),
        ast::Pat::Rest(r) => collect_pat_forward_idents(&r.arg, out),
        _ => {}
    }
}

/// A `var` or function of `stmts` that has the name of a parameter is a
/// binding of its own once a closure of the parameter list reads the name
/// (FunctionDeclarationInstantiation, 10.2.11 step 28): the closure keeps the
/// parameter. Such a `var` starts with the parameter's value, which the
/// returned declarations give it at body entry. Without such a closure the
/// two bindings cannot be told apart, and they stay one.
pub(crate) fn separate_vars_from_parameters(
    ctx: &mut LoweringContext,
    stmts: &[ast::Stmt],
    scope_start: usize,
    byte_offset: u32,
) -> Vec<Stmt> {
    if ctx.closure_read_params.is_empty() {
        return Vec::new();
    }
    let mut names = Vec::new();
    for stmt in stmts {
        collect_var_binding_names_from_stmt(stmt, &mut names);
        if let ast::Stmt::Decl(ast::Decl::Fn(f)) = stmt {
            if f.function.body.is_some() {
                names.push(f.ident.sym.to_string());
            }
        }
    }
    names.sort();
    names.dedup();
    let mut own = Vec::new();
    for name in names {
        let Some(pos) = ctx.locals.lookup_index_in_scope(&name, scope_start) else {
            continue;
        };
        let param = ctx.locals[pos].1;
        if !ctx.closure_read_params.contains(&param) {
            continue;
        }
        let id = ctx.define_local(name.clone(), Type::Any);
        ctx.var_hoisted_ids.insert(id);
        own.push(Stmt::Let {
            lexical: false,
            byte_offset,
            id,
            name,
            ty: Type::Any,
            mutable: true,
            init: Some(Expr::LocalGet(param)),
        });
    }
    own
}

/// Returns the (name, id) pairs newly created here (i.e. names that did not
/// already have a binding in the current scope, like a same-named param).
/// The caller emits an undefined-initialised `Stmt::Let` for each at body
/// entry: codegen creates local storage at the first `Stmt::Let` for an id,
/// so a read compiled before the nested decl (`if (c) break;` ahead of
/// `var c = ...` in the same loop body) would otherwise bake in an
/// `undefined` constant and never observe the later write.
fn predefine_var_bindings_in_function_body(
    ctx: &mut LoweringContext,
    stmts: &[ast::Stmt],
) -> Vec<(String, LocalId)> {
    let mut names = Vec::new();
    for stmt in stmts {
        collect_var_binding_names_from_stmt(stmt, &mut names);
    }
    names.sort();
    names.dedup();

    let mut created = Vec::new();
    let scope_start = ctx.scope_local_marks.last().copied().unwrap_or(0);
    for name in names {
        // O(1) innermost-in-scope lookup instead of an O(n) reverse scan of
        // `locals[scope_start..]` per var name — the per-binding scan made a
        // function body with N `var`s lower in O(n²) (#5267).
        let existing_current_scope = ctx
            .locals
            .lookup_index_in_scope(&name, scope_start)
            .map(|pos| ctx.locals[pos].1);
        let local_id = existing_current_scope.unwrap_or_else(|| {
            let id = ctx.define_local(name.clone(), Type::Any);
            created.push((name, id));
            id
        });
        ctx.var_hoisted_ids.insert(local_id);
    }

    // Annex B B.3.3 (#5297): in sloppy mode a block-nested `function f(){}`
    // also gets an enclosing-scope `var f` (undefined until the declaration
    // runs). Register one hoisted slot per such name and record name -> slot in
    // `annexb_block_fn_var_ids` so `lower_nested_fn_decl` can write the closure
    // into it at the declaration point while keeping the block-local binding
    // independent. Strict bodies get pure block scoping (no outer var).
    if !ctx.current_strict {
        // Forbidden: names for which the legacy `var` must be skipped. The
        // body's own top-level `let`/`const`/`class` make `var f` an early
        // error; `arguments` is excluded by spec. Parameters are handled below
        // (at this point only params and the `var`s collected just above are in
        // this scope — a `var`-hoisted binding is reusable, a non-hoisted one is
        // a parameter and yields to it).
        let mut forbidden = std::collections::HashSet::new();
        collect_lexical_decl_names(stmts, &mut forbidden);
        forbidden.insert("arguments".to_string());

        let mut all_names = Vec::new();
        let mut annexb_names = Vec::new();
        collect_annexb_block_fn_decl_names(stmts, &forbidden, &mut all_names, &mut annexb_names);
        ctx.annexb_block_fn_names_all.extend(all_names);
        annexb_names.sort();
        annexb_names.dedup();
        for name in annexb_names {
            let existing = ctx
                .locals
                .lookup_index_in_scope(&name, scope_start)
                .map(|pos| ctx.locals[pos].1);
            match existing {
                Some(id) if ctx.var_hoisted_ids.contains(&id) => {
                    // Shares the existing `var` binding (entry slot already
                    // emitted via `created` by the var pre-pass above).
                    ctx.annexb_block_fn_var_ids.insert(name, id);
                }
                Some(_) => {
                    // A parameter of the same name — B.3.3 yields to it.
                }
                None => {
                    let id = ctx.define_local(name.clone(), Type::Any);
                    created.push((name.clone(), id));
                    ctx.var_hoisted_ids.insert(id);
                    ctx.annexb_block_fn_var_ids.insert(name, id);
                }
            }
        }
    }

    created
}

/// Lower a function-body block, with support for ECMAScript function-decl
/// hoisting (issue #569). Pre-defines locals for every non-generator
/// `function name() {...}` at the block's top level so forward-reference
/// callsites resolve at HIR lowering time, then after the body is lowered
/// rearranges the resulting `Vec<Stmt>` so the hoisted FnDecls' `Stmt::Let`
/// entries appear before any other top-level statement (matching JS spec
/// "function declarations are hoisted AND initialized at function entry").
///
/// Sibling/forward captures need their box pre-allocated at the function
/// entry so the hoisted closure's `captures` list can stash a stable box
/// pointer instead of a TAG_UNDEFINED snapshot of the not-yet-run `Stmt::
/// Let`. We compute the set of (a) hoisted FnDecl ids referenced from any
/// closure body in the function, plus (b) function-body lets/consts
/// captured by any hoisted closure, and emit a synthetic `Stmt::Preallocate
/// Boxes(...)` at the very top of the result. Codegen consumes that variant
/// to alloca a slot+box for each id before any user statement runs.
pub fn lower_fn_body_block_stmt(
    ctx: &mut LoweringContext,
    span: swc_common::Span,
    stmts: &[ast::Stmt],
) -> Result<Vec<Stmt>> {
    // An arrow shares its enclosing function's variable scope; any other
    // function body may have a dynamic one (`lower::dynamic_eval`).
    if std::mem::take(&mut ctx.lowering_arrow_body) {
        return lower_fn_body_block_stmt_inner(ctx, span, stmts);
    }
    let strict =
        ctx.current_strict || crate::lower::stmt_list_starts_with_use_strict_directive(stmts);
    let scope = crate::lower::dynamic_eval::enter_function(ctx, stmts, strict);
    let body = lower_fn_body_block_stmt_inner(ctx, span, stmts);
    crate::lower::dynamic_eval::exit_function(ctx);
    let mut body = body?;
    if let Some(scope) = scope {
        body.insert(0, scope);
    }
    Ok(body)
}

fn lower_fn_body_block_stmt_inner(
    ctx: &mut LoweringContext,
    span: swc_common::Span,
    stmts: &[ast::Stmt],
) -> Result<Vec<Stmt>> {
    use std::collections::HashSet;

    let parent_strict = ctx.current_strict;
    ctx.current_strict =
        parent_strict || crate::lower::stmt_list_starts_with_use_strict_directive(stmts);
    // Annex B B.3.3 (#5297): this body's block-nested function declarations get
    // their own enclosing-scope `var` map; nested function bodies lowered while
    // we are inside this one save/restore their own, so take ours aside now and
    // restore it on every exit. `predefine_var_bindings_in_function_body`
    // repopulates it for this body below.
    let saved_annexb_block_fn_var_ids = std::mem::take(&mut ctx.annexb_block_fn_var_ids);
    let saved_annexb_block_fn_names_all = std::mem::take(&mut ctx.annexb_block_fn_names_all);
    // Nested `function*` declarations forward-referenced by an earlier sibling
    // in THIS body must use the closure-lowering path (see `lower_body_stmt`'s
    // FnDecl arm). Scope the set to this body and restore on every exit.
    let saved_nested_gen_fwd = std::mem::take(&mut ctx.nested_generator_forward_referenced);
    ctx.nested_generator_forward_referenced =
        crate::lower_decl::forward_referenced_nested_generators(stmts);
    // Boundary between outer-scope locals (+ this function's params, defined by
    // the caller before entry) and locals defined while lowering THIS body.
    // Used by the Phase 1.6 forward `let`/`const` pre-registration so a const
    // that shadows an outer binding still gets a fresh this-body local.
    let body_entry_locals_len = ctx.locals.len();
    // #6604: entries pushed while lowering THIS body belong to THIS body's
    // capture-refresh pass (their ids are this function's locals); drain the
    // suffix at body end, truncate on the error path so nothing leaks upward.
    let body_class_expr_captures_mark = ctx.body_class_expr_captures.len();
    let scope_start = ctx.scope_local_marks.last().copied().unwrap_or(0);
    let mut own_vars = separate_vars_from_parameters(ctx, stmts, scope_start, span.lo.0);
    let hoisted_var_slots = predefine_var_bindings_in_function_body(ctx, stmts);

    // Phase 1: pre-define hoisted FnDecl locals so forward references in
    // any earlier statement resolve via `lookup_local`. Generator and
    // async-generator FnDecls ARE included: `lower_body_stmt` lowers them to
    // a top-level function plus a source-position `Stmt::Let { init: FuncRef }`
    // binding the name. Spec function-declaration hoisting still applies to
    // generators, so a forward reference (`A.gen = gen` ABOVE the
    // `function* gen(){}` in a webpack/ncc inner module — next/dist/compiled/
    // edge-runtime's `consumeUint8ArrayReadableStream`) must resolve. We
    // pre-define the local here (so `lookup_local` succeeds at the forward
    // reference) and Phase 3 moves the FuncRef `Let` to the front (so it is
    // initialized before that reference runs). The FuncRef value is pure, so
    // reordering it ahead of other statements is safe.
    let mut hoisted_id_set: HashSet<LocalId> = HashSet::new();
    // The declarations themselves, by local and source position: a `var P`
    // beside `function P` shares the local, and its initializer runs in place.
    let mut hoisted_decls: HashSet<(LocalId, u32)> = HashSet::new();
    for stmt in stmts {
        if let ast::Stmt::Decl(ast::Decl::Fn(fn_decl)) = stmt {
            if fn_decl.function.body.is_none() {
                continue;
            }
            let name = fn_decl.ident.sym.to_string();
            // A generator that is not forward-referenced takes the top-level
            // `FuncRef` path; pre-defining its local would make its recursive
            // self-call read the enclosing function's slot (#13029).
            if fn_decl.function.is_generator
                && !ctx.nested_generator_forward_referenced.contains(&name)
            {
                continue;
            }
            // Reuse only a CURRENT-scope binding (a sibling `var`/`function`
            // hoisted into this same body). A same-named local from an OUTER
            // scope must be shadowed with a fresh local, else this declaration
            // would write into the outer binding's box at runtime.
            let local_id = if let Some(existing) = ctx.lookup_local_in_current_scope(&name) {
                existing
            } else {
                ctx.define_local(name.clone(), Type::Any)
            };
            hoisted_id_set.insert(local_id);
            hoisted_decls.insert((local_id, fn_decl.function.span.lo.0));
        }
    }

    // Phase 1.5: pre-register sibling class DECLARATION names so forward
    // references inside earlier statements/method bodies resolve to
    // `ClassRef` instead of the unknown-global sentinel. JS resolves
    // these at call time (vendored zod: `ZodType.optional()` calls
    // `ZodOptional.create(...)` declared far below in the same webpack
    // module function). Scoped: the previous set is restored on exit so
    // names don't leak across function bodies.
    let saved_forward_class_names = ctx.forward_class_names.clone();
    let saved_forward_class_decl_depth = ctx.forward_class_decl_depth.clone();
    let saved_class_renames = ctx.class_renames.clone();
    let cur_scope_depth = ctx.scope_depth;
    for stmt in stmts {
        if let ast::Stmt::Decl(ast::Decl::Class(class_decl)) = stmt {
            // Disambiguate a distinct same-named class declared in this body so
            // its references don't bind to a colliding `class X` elsewhere in
            // the bundled module (see `class_renames`).
            ctx.maybe_rename_colliding_class(&class_decl.ident);
            let cname = class_decl.ident.sym.to_string();
            // Record the (shallowest) scope depth this class is declared at so a
            // later bare-ident reference can compare it against a same-named
            // local by JS nearest-binding rules.
            ctx.forward_class_decl_depth
                .entry(cname.clone())
                .and_modify(|d| *d = (*d).min(cur_scope_depth))
                .or_insert(cur_scope_depth);
            ctx.forward_class_names.insert(cname);
        }
    }

    // Phase 1.6: pre-register top-level `let`/`const` Ident bindings of this
    // function body so a closure created EARLIER in the body — a hoisted
    // FnDecl, or an arrow / function expression assigned to a `const`/`let`
    // (`const handler = async (req, res) => { … later … }`) — that references
    // a binding declared LATER (`const later = …`) resolves it to the (boxed)
    // function-scope local instead of falling through to a `globalThis` read.
    // Next.js `router-server.js` `initialize()` does exactly this: the request
    // handler closure reads `relativeProjectDir`, a `const` declared ~400
    // lines later in the same function — without this it lowered to a global
    // read and threw `ReferenceError: relativeProjectDir is not defined` at
    // request time. Each pre-registered binding is boxed (`var_hoisted_ids`),
    // its declaration reuses the same id via `lexical_forward_decls`, and its
    // box is preallocated at function entry (`forward_boxed_ids`, merged into
    // the Phase-5 prealloc set below) so the earlier closure literal captures
    // the live box. Scoped to bindings a closure ACTUALLY references
    // (`collect_closure_referenced_idents`) — boxing every top-level binding
    // regressed Next.js at scale.
    //
    // CRUCIAL: these ids are NOT added to `hoisted_id_set`. Phase 3 hoists
    // every `Let { init: Closure }` in that set to the function top, which is
    // correct ONLY for `function` declarations (they hoist per spec). A
    // `const handler = async () => {}` does NOT hoist — reordering it ahead of
    // the bindings it depends on corrupted `initialize()` (the server exited
    // after "Ready"). We therefore prealloc the captured boxes directly
    // instead of routing through the FnDecl-hoisting machinery. Shared with the
    // function-expression body path (`lower_fn_expr`) via
    // `pre_register_forward_captured_lets`; also handles destructuring leaves
    // (`const { SpanKind } = api`).
    let forward_boxed_ids = pre_register_forward_captured_lets(ctx, stmts, body_entry_locals_len);

    // Phase 2: lower the body. The inner FnDecl arm in `lower_body_stmt`
    // calls `lookup_local(name)` and reuses our pre-defined id.
    let mut body = match lower_block_contents(ctx, stmts) {
        Ok(body) => body,
        Err(err) => {
            ctx.body_class_expr_captures
                .truncate(body_class_expr_captures_mark);
            ctx.current_strict = parent_strict;
            ctx.forward_class_names = saved_forward_class_names;
            ctx.forward_class_decl_depth = saved_forward_class_decl_depth;
            ctx.class_renames = saved_class_renames;
            ctx.annexb_block_fn_var_ids = saved_annexb_block_fn_var_ids;
            ctx.nested_generator_forward_referenced = saved_nested_gen_fwd;
            ctx.annexb_block_fn_names_all = saved_annexb_block_fn_names_all;
            return Err(err);
        }
    };
    // Re-register capture snapshots for classes declared in this body at
    // its END. The decl-site `RegisterClassCaptures` runs before later
    // statements assign captured vars (tsc emits TS-enum namespaces AFTER
    // the classes that reference them — vendored zod's
    // ZodFirstPartyTypeKind), so static-method snapshot reads and post-
    // return dynamic constructions need the FINAL values.
    //
    // MUST run while this body's `class_renames` are still ACTIVE, using the
    // RESOLVED class name (2026-07-02 audit P0): with the restore-first +
    // raw-ident order, factory B's renamed `class e` (→ `e$0`) re-registered
    // the OUTER factory's `e` with B's out-of-scope ids — codegen's LocalGet
    // soft-fallback then clobbered A's snapshot to all-undefined the moment
    // B ran, resurrecting the W6 undefined-captures class for every dynamic
    // construct of A's class; meanwhile `e$0` itself never got refreshed and
    // its forward-ref `new` sites never got their cap args appended.
    // Mirrors the function-expression twin (`lower_fn_expr`), including the
    // refresh-before-EVERY-return placement.
    {
        let mut re_reg_capsets: Vec<(Stmt, std::collections::HashSet<crate::types::LocalId>)> =
            Vec::new();
        for stmt in stmts {
            if let ast::Stmt::Decl(ast::Decl::Class(class_decl)) = stmt {
                let cname = ctx.resolve_class_name(class_decl.ident.sym.as_str());
                if let Some(captured) = ctx
                    .lookup_class_captures(&cname)
                    .map(<[crate::types::LocalId]>::to_vec)
                {
                    if !captured.is_empty() {
                        let captures: Vec<Expr> =
                            captured.iter().map(|id| Expr::LocalGet(*id)).collect();
                        // Sibling code lowered BEFORE this class registered
                        // its captures (forward refs — zod's
                        // `function createZodEnum(...) { return new
                        // ZodEnum({...}) }` declared above the class) has
                        // `new <class>(…)` sites with NO cap args appended;
                        // the inline binder then misfills the ctor params.
                        // Append the raw outer ids now; sites lowered after
                        // registration already end with exactly these ids
                        // and are skipped (tail-match guard). Class members
                        // were handled by `append_self_sites` with remapped
                        // ids — their tails don't match the raw ids, but
                        // they ALREADY carry appends; restrict this pass to
                        // non-member code by walking the lowered body only
                        // (member bodies live in pending_classes, not here;
                        // a static field initializer is body code that also
                        // stands in the pending class).
                        let cap_args: Vec<(crate::types::LocalId, crate::types::LocalId)> =
                            captured.iter().map(|id| (*id, *id)).collect();
                        super::class_captures::append_new_args_in_declaring_body(
                            ctx, &mut body, &cname, &cap_args,
                        );
                        let re_reg = crate::lower_decl::guard_shared_first_capture_snapshot(
                            ctx,
                            &cname,
                            Stmt::Expr(Expr::RegisterClassCaptures {
                                class_name: cname.clone(),
                                captures,
                            }),
                        );
                        re_reg_capsets.push((re_reg, captured.iter().copied().collect()));
                    }
                }
            }
        }
        // #6604: capturing class EXPRESSIONS lowered directly in this body
        // (`var Comparator = class _Comparator { … }`, argument-position
        // `register(class { … })`, …) need the same assignment-tracking
        // refresh as class declarations: semver assigns the captured
        // `parseOptions`/`debug` vars AFTER the class, so the evaluated heap
        // class object's `__perry_ctor_caps` array must be refreshed with the
        // live values. #6654 records a compiler-private owner local rather
        // than the shared template name, preserving factory-call isolation.
        // No `append_new_args_stmt` pass — a class expression's construct
        // sites are either static (binding-name `new C()`, live locals
        // appended at the site) or dynamic (replayed from the object's array).
        let class_expr_entries = ctx
            .body_class_expr_captures
            .split_off(body_class_expr_captures_mark);
        if !re_reg_capsets.is_empty() {
            crate::lower::expr_function::insert_class_declaration_refreshes(
                &mut body,
                &re_reg_capsets,
            );
            crate::lower::class_capture_scope::prune_out_of_scope_capture_refreshes(&mut body);
        }
        crate::lower::expr_function::apply_class_expr_capture_refreshes(
            &mut body,
            class_expr_entries,
        );
    }
    ctx.forward_class_names = saved_forward_class_names;
    ctx.forward_class_decl_depth = saved_forward_class_decl_depth;
    ctx.class_renames = saved_class_renames;

    // Undefined-initialised entry slots for hoisted `var`s declared in
    // nested blocks (see predefine_var_bindings_in_function_body docs).
    own_vars.extend(hoisted_var_slots.into_iter().map(|(name, id)| Stmt::Let {
        lexical: false,
        byte_offset: span.lo.0,
        id,
        name,
        ty: Type::Any,
        mutable: true,
        init: Some(Expr::Undefined),
    }));
    let var_slot_lets = own_vars;

    if hoisted_id_set.is_empty() && forward_boxed_ids.is_empty() {
        ctx.current_strict = parent_strict;
        ctx.annexb_block_fn_var_ids = saved_annexb_block_fn_var_ids;
        ctx.annexb_block_fn_names_all = saved_annexb_block_fn_names_all;
        ctx.nested_generator_forward_referenced = saved_nested_gen_fwd;
        let mut result = var_slot_lets;
        result.extend(body);
        return Ok(result);
    }

    // Phase 3: split — pull the `Stmt::Let` of every function declaration to
    // the front (preserving relative source order). Only the declaration is
    // instantiated at entry (ECMA-262 FunctionDeclarationInstantiation); the
    // initializer of a `var` with the same name is a statement like any other
    // (VariableStatement evaluation).
    let mut hoisted_lets: Vec<Stmt> = Vec::new();
    let mut other: Vec<Stmt> = Vec::new();
    for s in body {
        // A regular/async FnDecl lowers to a `Let { init: Closure }`; a
        // generator/async-generator FnDecl lowers to a `Let { init: FuncRef }`
        // (the body lives in a hoisted top-level function). Both forms are
        // hoisted to the front per spec function-declaration semantics.
        let is_hoisted = matches!(
            &s,
            Stmt::Let {
                id,
                byte_offset,
                init: Some(Expr::Closure { .. } | Expr::FuncRef(_)),
                ..
            } if hoisted_decls.contains(&(*id, *byte_offset))
        );
        if is_hoisted {
            hoisted_lets.push(s);
        } else {
            other.push(s);
        }
    }

    // Phase 4: compute the prealloc-box set via shared helper, then add the
    // forward-captured `let`/`const` boxes pre-registered in Phase 1.6. Those
    // are deliberately kept out of `hoisted_id_set` (so Phase 3 doesn't hoist
    // their non-hoistable `const = closure` declarations), so their boxes must
    // be preallocated here explicitly — the earlier closure literal captures
    // the box before the declaration assigns through it.
    let combined: Vec<Stmt> = hoisted_lets.iter().chain(other.iter()).cloned().collect();
    let mut prealloc = compute_prealloc_for_hoisted_closures(&combined, &hoisted_id_set);
    prealloc.retain(|id| !ctx.nested_forward_scope_ids.contains(id));
    for id in forward_boxed_ids {
        if !prealloc.contains(&id) {
            prealloc.push(id);
        }
    }
    prealloc.sort();

    // Split the prealloc set into TDZ-seeded lexical `let`/`const` boxes and
    // ordinary (`var` / hoisted-closure / FnDecl-capture) boxes. Only genuine
    // lexical bindings recorded in `tdz_forward_ids` get the TAG_TDZ sentinel;
    // everything else keeps the historical `undefined`-seeded behavior so a
    // forward-captured `var` or hoisted function still reads `undefined`, never
    // throws. The dead zone ends when the binding's own `Stmt::Let` runs.
    let mut tdz_prealloc: Vec<LocalId> = Vec::new();
    let mut plain_prealloc: Vec<LocalId> = Vec::new();
    for id in prealloc {
        if ctx.tdz_forward_ids.contains(&id) {
            tdz_prealloc.push(id);
        } else {
            plain_prealloc.push(id);
        }
    }

    // Phase 5: assemble the final body — PreallocateBoxes /
    // PreallocateTdzBoxes (if any), then the hoisted FnDecl Lets, then
    // everything else.
    let mut result: Vec<Stmt> = Vec::new();
    if !plain_prealloc.is_empty() {
        result.push(Stmt::PreallocateBoxes(plain_prealloc));
    }
    if !tdz_prealloc.is_empty() {
        result.push(Stmt::PreallocateTdzBoxes(tdz_prealloc));
    }
    result.extend(var_slot_lets);
    result.extend(hoisted_lets);
    result.extend(other);
    ctx.current_strict = parent_strict;
    ctx.annexb_block_fn_var_ids = saved_annexb_block_fn_var_ids;
    ctx.annexb_block_fn_names_all = saved_annexb_block_fn_names_all;
    ctx.nested_generator_forward_referenced = saved_nested_gen_fwd;
    Ok(result)
}

/// Compute the prealloc-box set for a function/arrow/fn-expr body that
/// performs ECMAScript function-decl hoisting. `body` is the already-
/// hoisted body (with FnDecl `Stmt::Let`s ahead of other top-level
/// stmts); `hoisted_id_set` is the set of LocalIds those FnDecls were
/// hoisted under. Returns the sorted list of LocalIds that need a
/// pre-allocated box at function entry — covers both (a) hoisted FnDecl
/// ids referenced from any closure body in this function (sibling
/// recursion), and (b) function-body let/const ids captured by any
/// hoisted closure (the closure literal is built before the let's source
/// position, so the let's box must already exist).
///
/// Issue #633: every function, arrow and fn-expr body that hoists function declarations
/// needs this analysis; skipping it leaves a capture-of-uninitialized-slot for hoisted
/// async fn decls that capture outer `let`s (the dispatch chain pattern in hono
/// `compose()`).
pub fn compute_prealloc_for_hoisted_closures(
    body: &[Stmt],
    hoisted_id_set: &std::collections::HashSet<LocalId>,
) -> Vec<LocalId> {
    use std::collections::HashSet;

    let mut closure_body_refs: HashSet<LocalId> = HashSet::new();
    for s in body {
        collect_refs_in_closure_bodies_stmt(s, &mut closure_body_refs);
    }

    let mut body_let_ids: HashSet<LocalId> = HashSet::new();
    for s in body {
        collect_top_level_let_ids_stmt(s, &mut body_let_ids);
    }

    let mut prealloc_set: HashSet<LocalId> = HashSet::new();
    for &id in hoisted_id_set {
        if closure_body_refs.contains(&id) {
            prealloc_set.insert(id);
        }
    }
    for s in body {
        if let Stmt::Let {
            id,
            init: Some(Expr::Closure { captures, .. }),
            ..
        } = s
        {
            if hoisted_id_set.contains(id) {
                for &cap in captures {
                    if body_let_ids.contains(&cap) && !hoisted_id_set.contains(&cap) {
                        prealloc_set.insert(cap);
                    }
                }
            }
        }
    }

    let mut prealloc: Vec<LocalId> = prealloc_set.into_iter().collect();
    prealloc.sort();
    prealloc
}

/// Collect every `LocalId` referenced (LocalGet / LocalSet / Update / etc.)
/// from inside any `Expr::Closure` body found within `stmt`. Used by
/// `lower_fn_body_block_stmt` to decide which hoisted FnDecl ids need a
/// pre-allocated box.
pub fn collect_refs_in_closure_bodies_stmt(
    stmt: &Stmt,
    out: &mut std::collections::HashSet<LocalId>,
) {
    match stmt {
        Stmt::Expr(e) | Stmt::Throw(e) => collect_refs_in_closure_bodies_expr(e, out),
        Stmt::Return(opt, _) => {
            if let Some(e) = opt {
                collect_refs_in_closure_bodies_expr(e, out);
            }
        }
        Stmt::Let { init, .. } => {
            if let Some(e) = init {
                collect_refs_in_closure_bodies_expr(e, out);
            }
        }
        Stmt::If {
            condition,
            then_branch,
            else_branch,
        } => {
            collect_refs_in_closure_bodies_expr(condition, out);
            for s in then_branch {
                collect_refs_in_closure_bodies_stmt(s, out);
            }
            if let Some(eb) = else_branch {
                for s in eb {
                    collect_refs_in_closure_bodies_stmt(s, out);
                }
            }
        }
        Stmt::While { condition, body } | Stmt::DoWhile { body, condition } => {
            collect_refs_in_closure_bodies_expr(condition, out);
            for s in body {
                collect_refs_in_closure_bodies_stmt(s, out);
            }
        }
        Stmt::For {
            init,
            condition,
            update,
            body,
        } => {
            if let Some(i) = init {
                collect_refs_in_closure_bodies_stmt(i, out);
            }
            if let Some(c) = condition {
                collect_refs_in_closure_bodies_expr(c, out);
            }
            if let Some(u) = update {
                collect_refs_in_closure_bodies_expr(u, out);
            }
            for s in body {
                collect_refs_in_closure_bodies_stmt(s, out);
            }
        }
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            for s in body {
                collect_refs_in_closure_bodies_stmt(s, out);
            }
            if let Some(c) = catch {
                for s in &c.body {
                    collect_refs_in_closure_bodies_stmt(s, out);
                }
            }
            if let Some(f) = finally {
                for s in f {
                    collect_refs_in_closure_bodies_stmt(s, out);
                }
            }
        }
        Stmt::Switch {
            discriminant,
            cases,
            ..
        } => {
            collect_refs_in_closure_bodies_expr(discriminant, out);
            for case in cases {
                if let Some(t) = &case.test {
                    collect_refs_in_closure_bodies_expr(t, out);
                }
                for s in &case.body {
                    collect_refs_in_closure_bodies_stmt(s, out);
                }
            }
        }
        Stmt::Labeled { body, .. } => collect_refs_in_closure_bodies_stmt(body, out),
        Stmt::Break
        | Stmt::Continue
        | Stmt::LabeledBreak(_)
        | Stmt::LabeledContinue(_)
        | Stmt::PreallocateBoxes(_)
        | Stmt::PreallocateTdzBoxes(_)
        | Stmt::ReleaseBoxes(_) => {}
    }
}

fn collect_refs_in_closure_bodies_expr(expr: &Expr, out: &mut std::collections::HashSet<LocalId>) {
    if let Expr::Closure { body, .. } = expr {
        // Inside a closure body — collect every reference (including refs
        // from any further-nested closures, since those run when the outer
        // closure runs, after the function body has set up bindings).
        let mut tmp_refs: Vec<LocalId> = Vec::new();
        let mut visited = std::collections::HashSet::new();
        for s in body {
            collect_local_refs_stmt(s, &mut tmp_refs, &mut visited);
        }
        for id in tmp_refs {
            out.insert(id);
        }
        return;
    }
    crate::walker::walk_expr_children(expr, &mut |child| {
        collect_refs_in_closure_bodies_expr(child, out)
    });
}

/// Collect `LocalId`s declared by a top-level `Stmt::Let` in `stmt`. Does
/// NOT recurse into nested blocks (those are block-scoped — their lets
/// aren't hoisted to function-entry).
pub fn collect_top_level_let_ids_stmt(stmt: &Stmt, out: &mut std::collections::HashSet<LocalId>) {
    match stmt {
        Stmt::Let { id, .. } => {
            out.insert(*id);
        }
        // Array-destructuring bindings (`let [a, b] = it`) lower to the iterator
        // protocol wrapped in a `Try` (see
        // `destructuring::pattern_binding::lower_array_pattern_binding`), so the
        // leaf `let`s live INSIDE the try body / its `if`s, not at the top level.
        // Recurse into those so a hoisted FnDecl that captures a destructured var
        // still gets its box preallocated at function entry. Without this, the
        // hoisted closure captures the not-yet-assigned, unboxed slot and reads
        // `undefined` — e.g. `const [K,_] = useState(0)` captured by a hoisted
        // handler. Loops are intentionally NOT recursed: a per-iteration `let`
        // needs a fresh box, not a single entry-prealloc.
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            for s in body {
                collect_top_level_let_ids_stmt(s, out);
            }
            if let Some(c) = catch {
                for s in &c.body {
                    collect_top_level_let_ids_stmt(s, out);
                }
            }
            if let Some(f) = finally {
                for s in f {
                    collect_top_level_let_ids_stmt(s, out);
                }
            }
        }
        Stmt::If {
            then_branch,
            else_branch,
            ..
        } => {
            for s in then_branch {
                collect_top_level_let_ids_stmt(s, out);
            }
            if let Some(eb) = else_branch {
                for s in eb {
                    collect_top_level_let_ids_stmt(s, out);
                }
            }
        }
        _ => {}
    }
}

/// Lower a block statement that introduces its own lexical scope for
/// `let`/`const`. Inner bindings shadow outer ones and are removed on exit.
/// `var` declarations remain visible (function-scoped).
pub fn lower_block_stmt_scoped(
    ctx: &mut LoweringContext,
    block: &ast::BlockStmt,
) -> Result<Vec<Stmt>> {
    let interfaces = enter_interface_scope(ctx, &block.stmts)?;
    let mark = ctx.push_block_scope();
    // #9466: this path does not route through `lower_block_contents`, so bracket
    // block-scoped class disambiguation here.
    let saved_class_renames = enter_class_rename_scope(ctx, &block.stmts);
    let saved_forward_classes = enter_forward_class_scope(ctx, &block.stmts);
    let stmts = lower_block_fn_decls(ctx, block);
    exit_forward_class_scope(ctx, saved_forward_classes);
    exit_class_rename_scope(ctx, saved_class_renames);
    exit_interface_scope(ctx, interfaces);
    // `?` deliberately AFTER the rename restore but BEFORE `pop_block_scope`,
    // preserving this function's original error control flow exactly.
    let stmts = stmts?;
    ctx.pop_block_scope(mark);
    Ok(stmts)
}

fn lower_block_fn_decls(ctx: &mut LoweringContext, block: &ast::BlockStmt) -> Result<Vec<Stmt>> {
    let tdz_boxes = rebind_nested_forward_scope_lets(ctx, &block.stmts);
    let fns = block_fns::enter(ctx, &block.stmts);
    // Lower in source order first: a declaration body may capture lexical
    // bindings declared earlier in the block. Only its runtime initializer is
    // hoisted after every reference has resolved to the correct LocalId.
    let body = lower_stmts_using_aware(ctx, &block.stmts);
    let hoisted = block_fns::leave(ctx, fns);
    let mut body = body?;
    let mut result = Vec::new();
    if !tdz_boxes.is_empty() {
        result.push(Stmt::PreallocateTdzBoxes(tdz_boxes));
    }
    result.extend(block_fns::take_out(ctx, &hoisted, &mut [&mut body]));
    result.extend(body);
    Ok(result)
}

/// Lower a sequence of body statements, desugaring `using` / `await using`
/// declarations into nested try/finally blocks that invoke the bound value's
/// `[Symbol.dispose]()` (sync `using`) or `await [Symbol.asyncDispose]()`
/// (`await using`) on block exit, in reverse declaration order. Issue #154.
///
/// Class methods written as `[Symbol.dispose]()` / `[Symbol.asyncDispose]()`
/// are renamed at lowering time (`lower_class_method`) to the stable string
/// names `__perry_dispose__` / `__perry_async_dispose__` so this desugarer
/// can dispatch via plain `obj.__perry_dispose__()` method calls.
///
/// Bindings whose initializer evaluates to `null` or `undefined` are skipped
/// per spec (no dispose call, no error). Multi-binding using declarations
/// (`using a = e1, b = e2`) are unrolled left-to-right with each binding
/// getting its own try/catch/finally so the rightmost disposes first. When a
/// body throw (or an earlier dispose throw) is followed by another dispose
/// throw, the later error is wrapped in a `SuppressedError` whose `.suppressed`
/// is the accumulated completion (spec `DisposeResources`).
/// The names (with their span offsets) `stmt` itself declares with a dead
/// zone: `let`, `const`, `class`, `using` and `await using`.
pub(crate) fn direct_lexical_idents(stmt: &ast::Stmt, out: &mut Vec<(String, u32)>) {
    match stmt {
        ast::Stmt::Decl(ast::Decl::Var(var_decl)) if var_decl.kind != ast::VarDeclKind::Var => {
            for decl in &var_decl.decls {
                if !crate::lower::ambient::declarator_binds_nothing(var_decl, decl) {
                    collect_pat_forward_idents(&decl.name, out);
                }
            }
        }
        ast::Stmt::Decl(ast::Decl::Class(class_decl)) => {
            out.push((class_decl.ident.sym.to_string(), class_decl.ident.span.lo.0));
        }
        ast::Stmt::Decl(ast::Decl::Using(using_decl)) => {
            for decl in &using_decl.decls {
                collect_pat_forward_idents(&decl.name, out);
            }
        }
        _ => {}
    }
}

/// What one [`enter_class_rename_scope`] bracket displaced.
pub(crate) enum DisplacedByClass {
    /// The enclosing scope's alias of the name to put back, if it had one. See
    /// `LoweringContext::class_renames`.
    Alias(String, Option<(String, u32)>),
    /// A variable the block's class hides.
    Local(String, LocalId),
}
pub(crate) type ClassRenameScopeSave = Vec<DisplacedByClass>;

/// #9466: scope-entry hook for a `{ … }`-shaped lexical scope — disambiguate
/// every `class X` declared DIRECTLY in `stmts` and return what to hand to
/// [`exit_class_rename_scope`] on the way out.
///
/// A `class` declaration is block-scoped, so a bare block, an `if`/`else`
/// branch, a loop body, a `try` / `catch` / `finally` block and a `switch` body
/// each shadow an enclosing same-named class exactly as a `let` does. Without the scan
/// two sibling `{ class X { … } }` blocks would register one ClassId between them and the
/// second block would silently run the first's body (#9466).
///
/// Record only what this call changed and undo exactly that, so an alias owned
/// by an enclosing scope survives the block.
pub(crate) fn enter_class_rename_scope(
    ctx: &mut LoweringContext,
    stmts: &[ast::Stmt],
) -> ClassRenameScopeSave {
    let mut saved = ClassRenameScopeSave::new();
    for stmt in stmts {
        let ast::Stmt::Decl(ast::Decl::Class(class_decl)) = stmt else {
            continue;
        };
        let name = class_decl.ident.sym.to_string();
        if let Some(displaced) = ctx.mint_class_rename(&class_decl.ident) {
            saved.push(DisplacedByClass::Alias(name.clone(), displaced));
        }
        // A class that is evaluated once has only its name, which a local of
        // the function (a `catch` parameter, a `let` around the block) would
        // win over, or the forward cell a use before the declaration needs.
        let forward = ctx.lexical_forward_decls.get(&class_decl.ident.span.lo.0);
        let forward = forward.copied();
        while let Some(index) = ctx
            .lookup_local_index(&name)
            .filter(|index| Some(ctx.locals[*index].1) != forward)
        {
            saved.push(DisplacedByClass::Local(name.clone(), ctx.locals[index].1));
            ctx.locals.rename_at(index, hidden_name(&name));
        }
    }
    saved
}

/// Undo an [`enter_class_rename_scope`] bracket, innermost mint first.
pub(crate) fn exit_class_rename_scope(ctx: &mut LoweringContext, saved: ClassRenameScopeSave) {
    for displaced in saved.into_iter().rev() {
        match displaced {
            DisplacedByClass::Alias(name, Some(entry)) => {
                ctx.class_renames.insert(name, entry);
            }
            DisplacedByClass::Alias(name, None) => {
                ctx.class_renames.remove(&name);
            }
            DisplacedByClass::Local(name, id) => {
                ctx.rename_binding(id, &hidden_name(&name), name.clone())
            }
        }
    }
}

/// Forward class declarations are lexical bindings just like `let`/`const`.
/// Register the names for the whole block so a closure lowered before a later
/// declaration resolves the class binding rather than an unresolved global.
/// Preserve enclosing entries because a same-named class in a nested block is
/// a distinct, nearer binding.
pub(crate) type ForwardClassScopeSave = Vec<(String, bool, Option<usize>)>;

pub(crate) fn enter_forward_class_scope(
    ctx: &mut LoweringContext,
    stmts: &[ast::Stmt],
) -> ForwardClassScopeSave {
    let mut saved = ForwardClassScopeSave::new();
    let mut entered = std::collections::HashSet::new();
    for stmt in stmts {
        let ast::Stmt::Decl(ast::Decl::Class(class_decl)) = stmt else {
            continue;
        };
        let name = class_decl.ident.sym.to_string();
        if !entered.insert(name.clone()) {
            continue;
        }
        let was_present = ctx.forward_class_names.contains(&name);
        let previous_depth = ctx
            .forward_class_decl_depth
            .insert(name.clone(), ctx.scope_depth);
        ctx.forward_class_names.insert(name.clone());
        saved.push((name, was_present, previous_depth));
    }
    saved
}

pub(crate) fn exit_forward_class_scope(ctx: &mut LoweringContext, saved: ForwardClassScopeSave) {
    for (name, was_present, previous_depth) in saved.into_iter().rev() {
        if !was_present {
            ctx.forward_class_names.remove(&name);
        }
        if let Some(depth) = previous_depth {
            ctx.forward_class_decl_depth.insert(name, depth);
        } else {
            ctx.forward_class_decl_depth.remove(&name);
        }
    }
}

pub fn lower_stmts_using_aware(
    ctx: &mut LoweringContext,
    stmts: &[ast::Stmt],
) -> Result<Vec<Stmt>> {
    let zone = dead_zone::enter(ctx, stmts.iter().map(dead_zone::Item::Stmt));
    let mut lowered = lower_stmts_using_aware_inner(ctx, stmts)?;
    dead_zone::leave(ctx, zone, &mut lowered);
    Ok(lowered)
}

fn lower_stmts_using_aware_inner(
    ctx: &mut LoweringContext,
    stmts: &[ast::Stmt],
) -> Result<Vec<Stmt>> {
    let mut result = Vec::new();
    for (i, stmt) in stmts.iter().enumerate() {
        if let ast::Stmt::Decl(ast::Decl::Using(using_decl)) = stmt {
            let is_async = using_decl.is_await;
            let mut binding_ids: Vec<LocalId> = Vec::new();
            for decl in &using_decl.decls {
                if !matches!(&decl.name, ast::Pat::Ident(_)) {
                    bail!("`using` / `await using` requires an identifier binding");
                }
                // Reuse lower_var_decl_with_destructuring so the binding's type
                // is inferred from `new ClassName(...)` initializers — that
                // makes `obj.__perry_dispose__()` route through static class-
                // method dispatch (`receiver_class_name` returns the class name
                // for `Type::Named` locals; without inference it stays `Any`
                // and the call goes nowhere on missing-method).
                let stmts = lower_var_decl_with_destructuring(ctx, decl, false, false)?;
                let mut decl_ids: Vec<LocalId> = Vec::new();
                for s in &stmts {
                    if let Stmt::Let { id, .. } = s {
                        binding_ids.push(*id);
                        decl_ids.push(*id);
                    }
                }
                result.extend(stmts);
                // Validate disposability at the declaration point (spec
                // `CreateDisposableResource`): a non-nullish initializer with no
                // callable `[Symbol.dispose]` / `[Symbol.asyncDispose]` throws a
                // `TypeError` here, before the block body runs. `null` /
                // `undefined` are accepted. The runtime `__perry_using_check__`
                // dispatch validates and returns; primitives throw via the
                // ordinary "not a function" method-call path.
                for &id in &decl_ids {
                    let check_call = Expr::Call {
                        byte_end: 0,
                        callee: Box::new(Expr::PropertyGet {
                            byte_end: 0,
                            byte_offset: decl.span.lo.0,
                            object: Box::new(Expr::LocalGet(id)),
                            property: "__perry_using_check__".to_string(),
                        }),
                        args: vec![Expr::Bool(is_async)],
                        type_args: Vec::new(),
                        byte_offset: decl.span.lo.0,
                        callee_text: None,
                    };
                    result.push(Stmt::If {
                        condition: Expr::Logical {
                            byte_offset: decl.span.lo.0,
                            op: LogicalOp::And,
                            left: Box::new(Expr::Compare {
                                byte_offset: decl.span.lo.0,
                                op: CompareOp::Ne,
                                left: Box::new(Expr::LocalGet(id)),
                                right: Box::new(Expr::Null),
                            }),
                            right: Box::new(Expr::Compare {
                                byte_offset: decl.span.lo.0,
                                op: CompareOp::Ne,
                                left: Box::new(Expr::LocalGet(id)),
                                right: Box::new(Expr::Undefined),
                            }),
                        },
                        then_branch: vec![Stmt::Expr(check_call)],
                        else_branch: None,
                    });
                }
            }
            // Recursively lower remaining stmts as the try body.
            let body_stmts = lower_stmts_using_aware(ctx, &stmts[i + 1..])?;
            // Wrap each binding in its own try/catch/finally — innermost
            // (rightmost binding) disposes first, giving reverse-declaration
            // order. Each level captures a thrown body completion into a pair
            // of locals (`__pending` / `__has`) so the finally can aggregate a
            // dispose-throw into a `SuppressedError` (spec `DisposeResources`):
            //
            //   let __pending; let __has = false;
            //   try { <inner> }
            //   catch (__c) { __pending = __c; __has = true; }
            //   finally {
            //     try { if (x != null) [await] x.<dispose>(); }
            //     catch (__d) {
            //        if (__has) __pending = new SuppressedError(__d, __pending);
            //        else { __pending = __d; __has = true; }
            //     }
            //     if (__has) throw __pending;
            //   }
            //
            // `try`/`finally` (not bare `catch`) is required so the disposal
            // runs on every abrupt completion of `<inner>` — `return` /
            // `break` / `continue` as well as `throw`. Nesting composes the
            // chaining: a body error becomes the innermost `suppressed`, and
            // each outer dispose-throw wraps the accumulated value, so the
            // last (outermost, first-declared) dispose throw is `.error`.
            let mut wrapped = body_stmts;
            for (level, &id) in binding_ids.iter().rev().enumerate() {
                let method_name = if is_async {
                    "__perry_async_dispose__"
                } else {
                    "__perry_dispose__"
                };
                let pending = ctx.fresh_local();
                let has = ctx.fresh_local();
                let body_err = ctx.fresh_local();
                let dispose_err = ctx.fresh_local();

                // if (id !== null && id !== undefined) [await] id.<method>()
                let null_check = Expr::Logical {
                    byte_offset: using_decl.span.lo.0,
                    op: LogicalOp::And,
                    left: Box::new(Expr::Compare {
                        byte_offset: using_decl.span.lo.0,
                        op: CompareOp::Ne,
                        left: Box::new(Expr::LocalGet(id)),
                        right: Box::new(Expr::Null),
                    }),
                    right: Box::new(Expr::Compare {
                        byte_offset: using_decl.span.lo.0,
                        op: CompareOp::Ne,
                        left: Box::new(Expr::LocalGet(id)),
                        right: Box::new(Expr::Undefined),
                    }),
                };
                let mut call_expr = Expr::Call {
                    byte_end: 0,
                    callee: Box::new(Expr::PropertyGet {
                        byte_end: 0,
                        byte_offset: using_decl.span.lo.0,
                        object: Box::new(Expr::LocalGet(id)),
                        property: method_name.to_string(),
                    }),
                    args: Vec::new(),
                    type_args: Vec::new(),
                    byte_offset: using_decl.span.lo.0,
                    callee_text: None,
                };
                if is_async {
                    call_expr = Expr::Await(Box::new(call_expr), using_decl.span.lo.0);
                }

                // catch (__d) { if (__has) __pending = new SuppressedError(__d,
                // __pending); else { __pending = __d; __has = true; } }
                let dispose_catch = CatchClause {
                    param: Some((dispose_err, format!("__perry_dispose_err_{level}"))),
                    body: vec![Stmt::If {
                        condition: Expr::LocalGet(has),
                        then_branch: vec![Stmt::Expr(Expr::LocalSet(
                            pending,
                            Box::new(Expr::New {
                                byte_end: 0,
                                class_name: "SuppressedError".to_string(),
                                args: vec![
                                    Expr::LocalGet(dispose_err),
                                    Expr::LocalGet(pending),
                                    Expr::String(
                                        "An error was suppressed during disposal".to_string(),
                                    ),
                                ],
                                type_args: Vec::new(),
                                byte_offset: using_decl.span.lo.0,
                                cap_args_appended: 0,
                            }),
                        ))],
                        else_branch: Some(vec![
                            Stmt::Expr(Expr::LocalSet(
                                pending,
                                Box::new(Expr::LocalGet(dispose_err)),
                            )),
                            Stmt::Expr(Expr::LocalSet(has, Box::new(Expr::Bool(true)))),
                        ]),
                    }],
                };

                let finally_stmts = vec![
                    Stmt::Try {
                        byte_offset: using_decl.span.lo.0,
                        body: vec![Stmt::If {
                            condition: null_check,
                            then_branch: vec![Stmt::Expr(call_expr)],
                            else_branch: None,
                        }],
                        catch: Some(dispose_catch),
                        finally: None,
                        forof_completion: None,
                    },
                    Stmt::If {
                        condition: Expr::LocalGet(has),
                        then_branch: vec![Stmt::Throw(Expr::LocalGet(pending))],
                        else_branch: None,
                    },
                ];

                let body_catch = CatchClause {
                    param: Some((body_err, format!("__perry_body_err_{level}"))),
                    body: vec![
                        Stmt::Expr(Expr::LocalSet(pending, Box::new(Expr::LocalGet(body_err)))),
                        Stmt::Expr(Expr::LocalSet(has, Box::new(Expr::Bool(true)))),
                    ],
                };

                wrapped = vec![
                    Stmt::Let {
                        lexical: false,
                        byte_offset: 0, /*HPOS*/
                        id: pending,
                        name: format!("__perry_pending_{level}"),
                        ty: Type::Any,
                        mutable: true,
                        init: Some(Expr::Undefined),
                    },
                    Stmt::Let {
                        lexical: false,
                        byte_offset: 0, /*HPOS*/
                        id: has,
                        name: format!("__perry_has_err_{level}"),
                        ty: Type::Any,
                        mutable: true,
                        init: Some(Expr::Bool(false)),
                    },
                    Stmt::Try {
                        byte_offset: using_decl.span.lo.0,
                        body: wrapped,
                        catch: Some(body_catch),
                        finally: Some(finally_stmts),
                        forof_completion: None,
                    },
                ];
            }
            result.extend(wrapped);
            return Ok(result);
        }
        result.extend(lower_body_stmt(ctx, stmt)?);
    }
    Ok(result)
}
