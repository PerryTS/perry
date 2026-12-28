//! Declaration lowering.
//!
//! Contains functions for lowering function declarations, class declarations,
//! enum declarations, interface declarations, type alias declarations,
//! constructors, class methods, getters, setters, and class properties.

use crate::types::{LocalId, Type};
use swc_ecma_ast as ast;

use crate::ir::*;
use crate::lower::{LoweringContext, throw_reference_error_expr};
use crate::lower_patterns::DestructuredParams;
use crate::lower_types::*;
use crate::walker::walk_expr_children_mut;

fn strip_for_await_expr_wrappers(mut expr: &ast::Expr) -> &ast::Expr {
    loop {
        expr = match expr {
            ast::Expr::TsAs(x) => &x.expr,
            ast::Expr::TsNonNull(x) => &x.expr,
            ast::Expr::TsConstAssertion(x) => &x.expr,
            ast::Expr::Paren(x) => &x.expr,
            _ => return expr,
        };
    }
}

pub(super) fn is_filehandle_readlines_for_await_target(
    ctx: &LoweringContext,
    expr: &ast::Expr,
) -> bool {
    matches!(
        infer_type_from_expr(strip_for_await_expr_wrappers(expr), ctx),
        Type::Named(name) if name == FILEHANDLE_READLINES_ITERATOR_TYPE
    )
}

pub(super) fn async_iterator_method_call(iterable: Expr, byte_offset: u32) -> Expr {
    Expr::Call {
        byte_end: 0,
        callee: Box::new(Expr::IndexGet {
            element_offset: 0,
            byte_offset,
            byte_end: 0,
            object: Box::new(iterable),
            index: Box::new(Expr::WellKnownSymbol("asyncIterator")),
        }),
        args: vec![],
        type_args: vec![],
        byte_offset,
        callee_text: None,
    }
}

/// Collect local IDs declared anywhere inside this statement tree (Let
/// statements, for-init Lets, catch-clause variables, etc.) — but do NOT
/// recurse into nested closures, since those introduce their own scope.
///
/// Used by the closure capture detector to filter out ids that are
/// shadowed by inner declarations. See the dayjs-#920 comment in the
/// closure-lowering site for context.
pub fn collect_let_decls_in_stmt(stmt: &Stmt, out: &mut std::collections::HashSet<LocalId>) {
    match stmt {
        Stmt::Let { id, .. } => {
            out.insert(*id);
        }
        Stmt::If {
            then_branch,
            else_branch,
            ..
        } => {
            for s in then_branch {
                collect_let_decls_in_stmt(s, out);
            }
            if let Some(else_stmts) = else_branch {
                for s in else_stmts {
                    collect_let_decls_in_stmt(s, out);
                }
            }
        }
        Stmt::While { body, .. } | Stmt::DoWhile { body, .. } => {
            for s in body {
                collect_let_decls_in_stmt(s, out);
            }
        }
        Stmt::Labeled { body, .. } => collect_let_decls_in_stmt(body, out),
        Stmt::For { init, body, .. } => {
            if let Some(init_stmt) = init {
                collect_let_decls_in_stmt(init_stmt, out);
            }
            for s in body {
                collect_let_decls_in_stmt(s, out);
            }
        }
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            for s in body {
                collect_let_decls_in_stmt(s, out);
            }
            if let Some(catch_clause) = catch {
                if let Some((id, _)) = catch_clause.param {
                    out.insert(id);
                }
                for s in &catch_clause.body {
                    collect_let_decls_in_stmt(s, out);
                }
            }
            if let Some(finally_stmts) = finally {
                for s in finally_stmts {
                    collect_let_decls_in_stmt(s, out);
                }
            }
        }
        Stmt::Switch { cases, .. } => {
            for case in cases {
                for s in &case.body {
                    collect_let_decls_in_stmt(s, out);
                }
            }
        }
        // Other forms don't introduce new bindings or only have expression payloads.
        _ => {}
    }
}

/// Put the statements that bind `params` in front of `body` and return how many
/// they are: the guard that applies each default and the bindings of each
/// pattern, in parameter order.
/// A guard whose default can run at any time goes ahead of every pattern, where
/// codegen looks for it (`signature_entry::sig_function`).
///
/// `body` gets its parameters' other statement form as well: a `var` that names
/// a parameter declares nothing (10.2.11 FunctionDeclarationInstantiation), so
/// its initializer is an assignment to the parameter. As a `Stmt::Let` it would
/// be a second definition, and an analysis that reads a local's values off its
/// `Let` would miss the argument.
pub(crate) fn prepend_param_prologue(
    params: &[Param],
    destructured: DestructuredParams,
    body: &mut Vec<Stmt>,
) -> usize {
    if !params.is_empty() {
        let bound = params.iter().map(|p| p.id);
        let bound = bound.chain(destructured.forward.iter().copied()).collect();
        assign_redeclared_params(&bound, body);
    }
    let mut out: Vec<Stmt> = Vec::new();
    if !destructured.forward.is_empty() {
        out.push(Stmt::PreallocateTdzBoxes(destructured.forward));
    }
    let mut guards_ahead = out.len();
    let mut bound = std::collections::HashSet::new();
    let mut destructured = destructured.bindings.into_iter().peekable();
    for (idx, param) in params.iter().enumerate() {
        if let Some(guard) = default_guard(params, idx) {
            let default = param.default.as_ref();
            if out.len() == guards_ahead || default.is_some_and(|d| runs_at_any_time(d, &bound)) {
                out.insert(guards_ahead, guard);
                guards_ahead += 1;
            } else {
                out.push(guard);
            }
        }
        if let Some((_, stmts)) = destructured.next_if(|(id, _)| *id == param.id) {
            for stmt in &stmts {
                collect_let_decls_in_stmt(stmt, &mut bound);
            }
            out.extend(stmts);
        }
    }
    let len = out.len();
    if len > 0 {
        out.append(body);
        *body = out;
    }
    len
}

/// Whether `default` makes a value without running code and reads no name of a
/// pattern, whose names are `bound`.
fn runs_at_any_time(default: &Expr, bound: &std::collections::HashSet<LocalId>) -> bool {
    match default {
        Expr::Undefined
        | Expr::Null
        | Expr::Bool(_)
        | Expr::Integer(_)
        | Expr::Number(_)
        | Expr::BigInt(_)
        | Expr::String(_)
        | Expr::FuncRef(_) => true,
        Expr::Closure { captures, .. } => captures.iter().all(|id| !bound.contains(id)),
        Expr::Array(..) => {
            crate::walker::all_expr_children(default, |child| runs_at_any_time(child, bound))
        }
        Expr::New { class_name, .. } if class_name.starts_with("__AnonShape") => {
            crate::walker::all_expr_children(default, |child| runs_at_any_time(child, bound))
        }
        _ => false,
    }
}

/// `if (p === undefined) p = <default>` for the parameter at `idx`.
fn default_guard(params: &[Param], idx: usize) -> Option<Stmt> {
    let param = &params[idx];
    if param.is_rest {
        return None;
    }
    let default_expr = param.default.as_ref()?;
    let tdz_param_ids: std::collections::HashSet<LocalId> = params[idx..]
        .iter()
        .filter(|p| p.arguments_object.is_none())
        .map(|p| p.id)
        .collect();
    let default_is_throw_helper = matches!(
        default_expr,
        Expr::Call { callee, .. } | Expr::RegionCall { callee, .. }
            if matches!(
                callee.as_ref(),
                Expr::ExternFuncRef { name, .. } if name.starts_with("js_throw_")
            )
    );
    let default_is_eval_syntax_error = matches!(
        default_expr,
        Expr::SyntaxErrorNew(msg, _)
            if matches!(
                msg.as_ref(),
                Expr::String(message)
                    if message.starts_with("eval var declaration conflicts with")
            )
    );
    Some(Stmt::If {
        condition: Expr::Compare {
            byte_offset: param.byte_offset,
            op: CompareOp::Eq,
            left: Box::new(Expr::LocalGet(param.id)),
            right: Box::new(Expr::Undefined),
        },
        then_branch: if default_is_throw_helper || default_is_eval_syntax_error {
            vec![Stmt::Throw(default_expr.clone())]
        } else {
            let mut default_value = default_expr.clone();
            rewrite_default_param_tdz_refs(&mut default_value, &tdz_param_ids);
            vec![Stmt::Expr(Expr::LocalSet(
                param.id,
                Box::new(default_value),
            ))]
        },
        else_branch: None,
    })
}

fn assign_redeclared_params(bound: &std::collections::HashSet<LocalId>, stmts: &mut [Stmt]) {
    for stmt in stmts {
        match stmt {
            Stmt::Let { id, init, .. } if bound.contains(id) => {
                *stmt = Stmt::Expr(match init.take() {
                    Some(value) => Expr::LocalSet(*id, Box::new(value)),
                    None => Expr::Undefined,
                });
            }
            // The call gives a captured parameter its cell, or the prologue does.
            Stmt::PreallocateBoxes(ids) | Stmt::PreallocateTdzBoxes(ids) => {
                ids.retain(|id| !bound.contains(id))
            }
            Stmt::If {
                then_branch,
                else_branch,
                ..
            } => {
                assign_redeclared_params(bound, then_branch);
                if let Some(else_branch) = else_branch {
                    assign_redeclared_params(bound, else_branch);
                }
            }
            Stmt::While { body, .. } | Stmt::DoWhile { body, .. } => {
                assign_redeclared_params(bound, body)
            }
            Stmt::Labeled { body, .. } => {
                assign_redeclared_params(bound, std::slice::from_mut(body))
            }
            Stmt::For { init, body, .. } => {
                if let Some(init) = init {
                    assign_redeclared_params(bound, std::slice::from_mut(init));
                }
                assign_redeclared_params(bound, body);
            }
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                assign_redeclared_params(bound, body);
                if let Some(catch) = catch {
                    assign_redeclared_params(bound, &mut catch.body);
                }
                if let Some(finally) = finally {
                    assign_redeclared_params(bound, finally);
                }
            }
            Stmt::Switch { cases, .. } => {
                for case in cases {
                    assign_redeclared_params(bound, &mut case.body);
                }
            }
            _ => {}
        }
    }
}

fn rewrite_default_param_tdz_refs(
    expr: &mut Expr,
    tdz_param_ids: &std::collections::HashSet<LocalId>,
) {
    match expr {
        Expr::LocalGet(id) if tdz_param_ids.contains(id) => {
            *expr = throw_reference_error_expr("js_throw_reference_error_unresolved_get");
            return;
        }
        Expr::LocalSet(id, value) if tdz_param_ids.contains(id) => {
            rewrite_default_param_tdz_refs(value, tdz_param_ids);
            let value = std::mem::replace(value.as_mut(), Expr::Undefined);
            *expr = Expr::Sequence(vec![
                value,
                throw_reference_error_expr("js_throw_reference_error_unresolved_assignment"),
            ]);
            return;
        }
        Expr::Update { id, .. } | Expr::ArrayPop(id) | Expr::ArrayShift(id)
            if tdz_param_ids.contains(id) =>
        {
            *expr = throw_reference_error_expr("js_throw_reference_error_unresolved_get");
            return;
        }
        Expr::ArrayPush { array_id, .. }
        | Expr::ArrayPushSpread { array_id, .. }
        | Expr::ArrayUnshift { array_id, .. }
        | Expr::ArraySplice { array_id, .. }
        | Expr::ArrayCopyWithin { array_id, .. }
            if tdz_param_ids.contains(array_id) =>
        {
            *expr = throw_reference_error_expr("js_throw_reference_error_unresolved_get");
            return;
        }
        Expr::SetAdd { set_id, .. } if tdz_param_ids.contains(set_id) => {
            *expr = throw_reference_error_expr("js_throw_reference_error_unresolved_get");
            return;
        }
        Expr::Closure { .. } => return,
        _ => {}
    }

    walk_expr_children_mut(expr, &mut |child| {
        rewrite_default_param_tdz_refs(child, tdz_param_ids)
    });
}

/// Detect the computed key `[Symbol.iterator]` in a class method / object
/// literal. Recognizes the standard `Symbol.iterator` form — doesn't try to
/// evaluate arbitrary expressions, which is enough for `*[Symbol.iterator]()`
/// as emitted by SWC for user code.
pub fn is_symbol_iterator_key(expr: &ast::Expr) -> bool {
    if let ast::Expr::Member(member) = expr {
        if let (ast::Expr::Ident(obj), ast::MemberProp::Ident(prop)) =
            (member.obj.as_ref(), &member.prop)
        {
            return obj.sym.as_ref() == "Symbol" && prop.sym.as_ref() == "iterator";
        }
    }
    false
}

/// Detect the computed key `[util.inspect.custom]` / `[inspect.custom]` in a
/// class method / object literal. Mirrors the AST pattern recognised by
/// `lower_member_expression` in `expr_member.rs` so the same `inspect.custom`
/// pattern that becomes `Symbol.for("nodejs.util.inspect.custom")` as a value
/// is detected as a method key too. Refs #1248.
pub fn is_inspect_custom_key(ctx: &LoweringContext, expr: &ast::Expr) -> bool {
    let member = match expr {
        ast::Expr::Member(m) => m,
        _ => return false,
    };
    let prop_ident = match &member.prop {
        ast::MemberProp::Ident(p) => p,
        _ => return false,
    };
    if prop_ident.sym.as_ref() != "custom" {
        return false;
    }
    // Case A: `inspect.custom` where `inspect` is a named import from
    // `node:util`.
    if let ast::Expr::Ident(obj_ident) = member.obj.as_ref() {
        if let Some((module_name, Some(method_name))) =
            ctx.lookup_native_module(obj_ident.sym.as_ref())
        {
            if (module_name == "util" || module_name == "node:util") && method_name == "inspect" {
                return true;
            }
        }
    }
    // Case B: `util.inspect.custom` where `util` is a whole-module alias.
    if let ast::Expr::Member(inner) = member.obj.as_ref() {
        if let (ast::Expr::Ident(obj_ident), ast::MemberProp::Ident(inner_prop)) =
            (inner.obj.as_ref(), &inner.prop)
        {
            let obj_name = obj_ident.sym.to_string();
            let is_util_module =
                obj_name == "util" || ctx.lookup_builtin_module_alias(&obj_name) == Some("util");
            if is_util_module && inner_prop.sym.as_ref() == "inspect" {
                return true;
            }
        }
    }
    false
}

/// Detect the computed key `[Symbol.<well-known>]` in a class method (static
/// method, getter, regular method). Returns the short well-known name
/// ("toPrimitive", "hasInstance", "toStringTag", "iterator", "asyncIterator",
/// "dispose", "asyncDispose") if the expression matches `Symbol.X` for a
/// supported well-known.
pub fn symbol_well_known_key(expr: &ast::Expr) -> Option<&'static str> {
    if let ast::Expr::Member(member) = expr {
        if let (ast::Expr::Ident(obj), ast::MemberProp::Ident(prop)) =
            (member.obj.as_ref(), &member.prop)
        {
            if obj.sym.as_ref() != "Symbol" {
                return None;
            }
            return match prop.sym.as_ref() {
                "toPrimitive" => Some("toPrimitive"),
                "hasInstance" => Some("hasInstance"),
                "toStringTag" => Some("toStringTag"),
                "iterator" => Some("iterator"),
                "asyncIterator" => Some("asyncIterator"),
                "dispose" => Some("dispose"),
                "asyncDispose" => Some("asyncDispose"),
                _ => None,
            };
        }
    }
    None
}

/// Pre-scan a function body to detect references to the `arguments` identifier.
/// Stops descent at nested function declarations and arrow functions, since
/// those have their own `arguments` binding (or, for arrows, inherit the
/// enclosing function's). For our purposes, "uses arguments anywhere in the
/// direct body or nested arrows" is sufficient — nested regular functions
/// shadow with their own arguments object.
pub fn body_uses_arguments(body: &[ast::Stmt]) -> bool {
    for stmt in body {
        if stmt_uses_arguments(stmt) {
            return true;
        }
    }
    false
}

fn stmt_uses_arguments(stmt: &ast::Stmt) -> bool {
    match stmt {
        ast::Stmt::Block(b) => body_uses_arguments(&b.stmts),
        ast::Stmt::Expr(e) => expr_uses_arguments(&e.expr),
        ast::Stmt::Return(r) => r.arg.as_deref().map(expr_uses_arguments).unwrap_or(false),
        ast::Stmt::If(i) => {
            expr_uses_arguments(&i.test)
                || stmt_uses_arguments(&i.cons)
                || i.alt.as_deref().map(stmt_uses_arguments).unwrap_or(false)
        }
        ast::Stmt::While(w) => expr_uses_arguments(&w.test) || stmt_uses_arguments(&w.body),
        ast::Stmt::DoWhile(w) => expr_uses_arguments(&w.test) || stmt_uses_arguments(&w.body),
        ast::Stmt::For(f) => {
            f.init.as_ref().is_some_and(|init| match init {
                ast::VarDeclOrExpr::VarDecl(v) => v
                    .decls
                    .iter()
                    .any(|d| d.init.as_deref().is_some_and(expr_uses_arguments)),
                ast::VarDeclOrExpr::Expr(e) => expr_uses_arguments(e),
            }) || f.test.as_deref().map(expr_uses_arguments).unwrap_or(false)
                || f.update
                    .as_deref()
                    .map(expr_uses_arguments)
                    .unwrap_or(false)
                || stmt_uses_arguments(&f.body)
        }
        ast::Stmt::ForIn(f) => expr_uses_arguments(&f.right) || stmt_uses_arguments(&f.body),
        ast::Stmt::ForOf(f) => expr_uses_arguments(&f.right) || stmt_uses_arguments(&f.body),
        ast::Stmt::Try(t) => {
            body_uses_arguments(&t.block.stmts)
                || t.handler
                    .as_ref()
                    .map(|h| body_uses_arguments(&h.body.stmts))
                    .unwrap_or(false)
                || t.finalizer
                    .as_ref()
                    .map(|f| body_uses_arguments(&f.stmts))
                    .unwrap_or(false)
        }
        ast::Stmt::Switch(s) => {
            expr_uses_arguments(&s.discriminant)
                || s.cases.iter().any(|c| body_uses_arguments(&c.cons))
        }
        ast::Stmt::Decl(ast::Decl::Var(v)) => v
            .decls
            .iter()
            .any(|d| d.init.as_deref().map(expr_uses_arguments).unwrap_or(false)),
        ast::Stmt::Throw(t) => expr_uses_arguments(&t.arg),
        ast::Stmt::Labeled(l) => stmt_uses_arguments(&l.body),
        _ => false,
    }
}

pub(crate) fn expr_uses_arguments(expr: &ast::Expr) -> bool {
    match expr {
        ast::Expr::Ident(i) => i.sym.as_ref() == "arguments",
        ast::Expr::Call(c) => {
            let callee_uses = match &c.callee {
                ast::Callee::Expr(e) => expr_uses_arguments(e),
                _ => false,
            };
            callee_uses || c.args.iter().any(|a| expr_uses_arguments(&a.expr))
        }
        ast::Expr::Member(m) => {
            expr_uses_arguments(&m.obj)
                || matches!(&m.prop, ast::MemberProp::Computed(c) if expr_uses_arguments(&c.expr))
        }
        ast::Expr::Bin(b) => expr_uses_arguments(&b.left) || expr_uses_arguments(&b.right),
        ast::Expr::Unary(u) => expr_uses_arguments(&u.arg),
        ast::Expr::Update(u) => expr_uses_arguments(&u.arg),
        ast::Expr::Cond(c) => {
            expr_uses_arguments(&c.test)
                || expr_uses_arguments(&c.cons)
                || expr_uses_arguments(&c.alt)
        }
        ast::Expr::Assign(a) => {
            assign_target_uses_arguments(&a.left) || expr_uses_arguments(&a.right)
        }
        ast::Expr::Paren(p) => expr_uses_arguments(&p.expr),
        ast::Expr::TsAs(t) => expr_uses_arguments(&t.expr),
        ast::Expr::TsNonNull(t) => expr_uses_arguments(&t.expr),
        ast::Expr::TsTypeAssertion(t) => expr_uses_arguments(&t.expr),
        ast::Expr::Tpl(t) => t.exprs.iter().any(|e| expr_uses_arguments(e)),
        ast::Expr::Array(a) => a.elems.iter().any(|el| {
            el.as_ref()
                .map(|e| expr_uses_arguments(&e.expr))
                .unwrap_or(false)
        }),
        ast::Expr::Object(o) => o.props.iter().any(|p| match p {
            ast::PropOrSpread::Spread(s) => expr_uses_arguments(&s.expr),
            ast::PropOrSpread::Prop(p) => {
                let key = match p.as_ref() {
                    ast::Prop::Shorthand(name) => return name.sym.as_ref() == "arguments",
                    ast::Prop::KeyValue(kv) if expr_uses_arguments(&kv.value) => return true,
                    ast::Prop::KeyValue(kv) => &kv.key,
                    ast::Prop::Method(m) => &m.key,
                    ast::Prop::Getter(g) => &g.key,
                    ast::Prop::Setter(s) => &s.key,
                    _ => return false,
                };
                matches!(key, ast::PropName::Computed(key) if expr_uses_arguments(&key.expr))
            }
        }),
        ast::Expr::New(n) => {
            expr_uses_arguments(&n.callee)
                || n.args
                    .as_ref()
                    .map(|args| args.iter().any(|a| expr_uses_arguments(&a.expr)))
                    .unwrap_or(false)
        }
        // Arrows inherit `arguments` from the enclosing function (per spec).
        // If an inner arrow references `arguments`, the enclosing non-arrow
        // function must synthesize the binding so the arrow's closure
        // capture mechanism can see it via the scope chain.
        ast::Expr::Arrow(a) => {
            a.params.iter().any(param_pat_uses_arguments)
                || match &*a.body {
                    ast::ArrowFunctionBody::FunctionBody(b) => body_uses_arguments(&b.stmts),
                    ast::ArrowFunctionBody::Expr(e) => expr_uses_arguments(e),
                }
        }
        // Sequence (comma) expressions: `return n.date = t, n.args = arguments, x`.
        // Minified bundlers (e.g. dayjs) hide `arguments` inside these, so the
        // synthetic-arguments pre-scan must descend through every operand.
        ast::Expr::Seq(s) => s.exprs.iter().any(|e| expr_uses_arguments(e)),
        ast::Expr::Await(a) => expr_uses_arguments(&a.arg),
        ast::Expr::Yield(y) => y.arg.as_deref().map(expr_uses_arguments).unwrap_or(false),
        ast::Expr::OptChain(o) => match &*o.base {
            ast::OptChainBase::Member(m) => {
                expr_uses_arguments(&m.obj)
                    || matches!(&m.prop, ast::MemberProp::Computed(c) if expr_uses_arguments(&c.expr))
            }
            ast::OptChainBase::Call(c) => {
                expr_uses_arguments(&c.callee)
                    || c.args.iter().any(|a| expr_uses_arguments(&a.expr))
            }
        },
        ast::Expr::SuperProp(sp) => {
            matches!(&sp.prop, ast::SuperProp::Computed(c) if expr_uses_arguments(&c.expr))
        }
        ast::Expr::TaggedTpl(t) => {
            expr_uses_arguments(&t.tag) || t.tpl.exprs.iter().any(|e| expr_uses_arguments(e))
        }
        // Don't descend into nested function declarations or function
        // expressions — those have their own `arguments` binding that
        // shadows the enclosing scope.
        _ => false,
    }
}

fn assign_target_uses_arguments(target: &ast::AssignTarget) -> bool {
    match target {
        ast::AssignTarget::Simple(simple) => simple_assign_target_uses_arguments(simple),
        ast::AssignTarget::Pat(pat) => pat_uses_arguments(pat),
    }
}

fn simple_assign_target_uses_arguments(target: &ast::SimpleAssignTarget) -> bool {
    match target {
        ast::SimpleAssignTarget::Ident(i) => i.id.sym.as_ref() == "arguments",
        ast::SimpleAssignTarget::Member(m) => {
            expr_uses_arguments(&m.obj)
                || matches!(&m.prop, ast::MemberProp::Computed(c) if expr_uses_arguments(&c.expr))
        }
        ast::SimpleAssignTarget::Paren(p) => expr_uses_arguments(&p.expr),
        ast::SimpleAssignTarget::TsAs(t) => expr_uses_arguments(&t.expr),
        ast::SimpleAssignTarget::TsNonNull(t) => expr_uses_arguments(&t.expr),
        ast::SimpleAssignTarget::TsTypeAssertion(t) => expr_uses_arguments(&t.expr),
        ast::SimpleAssignTarget::TsSatisfies(t) => expr_uses_arguments(&t.expr),
        _ => false,
    }
}

fn pat_uses_arguments(pat: &ast::AssignTargetPat) -> bool {
    match pat {
        ast::AssignTargetPat::Array(a) => a.elems.iter().flatten().any(binding_pat_uses_arguments),
        ast::AssignTargetPat::Object(o) => o.props.iter().any(|prop| match prop {
            ast::ObjectPatProp::KeyValue(kv) => binding_pat_uses_arguments(&kv.value),
            ast::ObjectPatProp::Assign(a) => {
                a.key.sym.as_ref() == "arguments"
                    || a.value.as_deref().map(expr_uses_arguments).unwrap_or(false)
            }
            ast::ObjectPatProp::Rest(r) => binding_pat_uses_arguments(&r.arg),
        }),
        ast::AssignTargetPat::Invalid(_) => false,
    }
}

fn binding_pat_uses_arguments(pat: &ast::Pat) -> bool {
    match pat {
        ast::Pat::Ident(i) => i.id.sym.as_ref() == "arguments",
        ast::Pat::Array(a) => a.elems.iter().flatten().any(binding_pat_uses_arguments),
        ast::Pat::Rest(r) => binding_pat_uses_arguments(&r.arg),
        ast::Pat::Object(o) => o.props.iter().any(|prop| match prop {
            ast::ObjectPatProp::KeyValue(kv) => binding_pat_uses_arguments(&kv.value),
            ast::ObjectPatProp::Assign(a) => {
                a.key.sym.as_ref() == "arguments"
                    || a.value.as_deref().map(expr_uses_arguments).unwrap_or(false)
            }
            ast::ObjectPatProp::Rest(r) => binding_pat_uses_arguments(&r.arg),
        }),
        ast::Pat::Assign(a) => binding_pat_uses_arguments(&a.left) || expr_uses_arguments(&a.right),
        ast::Pat::Expr(e) => expr_uses_arguments(e),
        ast::Pat::Invalid(_) => false,
    }
}

pub fn body_has_use_strict(body: &[ast::Stmt]) -> bool {
    for stmt in body {
        let Some(directive) = crate::lower::string_directive_stmt_lit(stmt) else {
            return false;
        };
        if crate::lower::is_raw_use_strict_directive(directive) {
            return true;
        }
    }
    false
}

pub fn params_are_simple_arguments_list(params: &[ast::Param]) -> bool {
    params.iter().all(|param| match &param.pat {
        ast::Pat::Ident(ident) => ident.id.sym.as_ref() == "this" || !ident.id.sym.is_empty(),
        _ => false,
    })
}

/// The parameters a sloppy simple-parameter function maps into its
/// arguments object: those its body names (any identifier with the
/// parameter's name, nested closures included). An unnamed parameter's alias
/// is unobservable: no code can read or write the binding, so the arguments
/// element is plain data. A body that can name a binding dynamically (`eval`,
/// `with`) maps every parameter.
pub fn mapped_argument_parameter_ids(
    params: &[Param],
    body: Option<&ast::FunctionBody>,
) -> Vec<(u32, LocalId)> {
    use swc_ecma_visit::{Visit, VisitWith};
    struct Names {
        names: std::collections::HashSet<String>,
        dynamic: bool,
    }
    impl Visit for Names {
        fn visit_ident(&mut self, i: &ast::Ident) {
            if &*i.sym == "eval" {
                self.dynamic = true;
            }
            self.names.insert(i.sym.to_string());
        }
        fn visit_with_stmt(&mut self, w: &ast::WithStmt) {
            self.dynamic = true;
            w.visit_children_with(self);
        }
    }
    let mut named = Names {
        names: std::collections::HashSet::new(),
        dynamic: false,
    };
    if let Some(body) = body {
        body.visit_with(&mut named);
    }
    let mut seen = std::collections::HashSet::new();
    let mut mapped = Vec::new();
    for (idx, param) in params.iter().enumerate().rev() {
        if param.is_rest || param.arguments_object.is_some() {
            continue;
        }
        if !named.dynamic && !named.names.contains(&param.name) {
            seen.insert(param.name.clone());
            continue;
        }
        if seen.insert(param.name.clone()) {
            mapped.push((idx as u32, param.id));
        }
    }
    mapped
}

/// True when any parameter's DEFAULT expression references `arguments`
/// (`method(x = arguments[2], y) {}`). Parameter defaults evaluate in the
/// function's own scope, so they see the same arguments object as the body —
/// the synthetic-arguments check must include them (test262
/// class/params-dflt-meth-ref-arguments).
pub fn params_use_arguments(params: &[ast::Param]) -> bool {
    params.iter().any(|p| param_pat_uses_arguments(&p.pat))
}

pub(crate) fn param_pat_uses_arguments(pat: &ast::Pat) -> bool {
    match pat {
        ast::Pat::Assign(a) => expr_uses_arguments(&a.right) || param_pat_uses_arguments(&a.left),
        ast::Pat::Array(arr) => arr.elems.iter().flatten().any(param_pat_uses_arguments),
        ast::Pat::Object(obj) => obj.props.iter().any(|p| match p {
            ast::ObjectPatProp::Assign(a) => {
                a.value.as_deref().map(expr_uses_arguments).unwrap_or(false)
            }
            ast::ObjectPatProp::KeyValue(kv) => param_pat_uses_arguments(&kv.value),
            ast::ObjectPatProp::Rest(r) => param_pat_uses_arguments(&r.arg),
        }),
        ast::Pat::Rest(r) => param_pat_uses_arguments(&r.arg),
        _ => false,
    }
}

/// Synthesize a hidden raw-arguments parameter. Call after lowering the user's
/// parameters, before lowering the body, when the body references `arguments`
/// and the user hasn't already bound it explicitly.
pub fn append_synthetic_arguments_param(
    ctx: &mut LoweringContext,
    params: &mut Vec<Param>,
    strict: bool,
    simple_parameters: bool,
    restricted_callee: bool,
    mapped_parameter_ids: Vec<(u32, LocalId)>,
    // Source offset of the function whose `arguments` object this binds.
    byte_offset: u32,
) {
    let arguments_id = ctx.define_local(
        "arguments".to_string(),
        Type::Named("__perry_arguments_object".into()),
    );
    let has_user_rest = params.iter().any(|p| p.is_rest);
    params.push(Param {
        byte_offset: byte_offset,
        id: arguments_id,
        name: "arguments".to_string(),
        ty: Type::Named("__perry_arguments_object".into()),
        default: None,
        decorators: Vec::new(),
        is_rest: !has_user_rest,
        optional: false,
        arguments_object: Some(ArgumentsObjectMeta {
            strict,
            simple_parameters,
            mapped_parameter_ids,
            restricted_callee,
        }),
    });
}

/// Scope a member-lowering closure with `ctx.current_class_member_is_static`
/// set for the member's staticness (restored afterwards).
pub(crate) fn with_static_member_context<T>(
    ctx: &mut LoweringContext,
    is_static: bool,
    f: impl FnOnce(&mut LoweringContext) -> anyhow::Result<T>,
) -> anyhow::Result<T> {
    let old = ctx.current_class_member_is_static;
    ctx.current_class_member_is_static = is_static;
    let result = f(ctx);
    ctx.current_class_member_is_static = old;
    result
}

/// Outcome of `lower_well_known_computed_method` for a class method whose
/// computed key is a well-known symbol (`[Symbol.asyncIterator]() {}`,
/// `static [Symbol.hasInstance]() {}`, `get [Symbol.toStringTag]() {}`, …).
pub(crate) enum WellKnownComputedMethod {
    /// A recognized well-known symbol in a form perry doesn't implement
    /// yet — the caller drops the member, preserving the historical behavior.
    Unsupported,
}

/// Shared lowering for class methods keyed by a well-known symbol. Both the
/// class-declaration path (`lower_class_decl`) and the class-expression path
/// (`lower_class_from_ast`) call this from their computed-key match arm, so
/// `const C = class { [Symbol.asyncIterator]() {…} }` registers the same
/// vtable entries as the equivalent class declaration. Pre-fix the
/// expression path fell through `_ => continue` and silently dropped every
/// well-known-symbol method except `@@iterator`, so `for await (… of
/// new C())` threw `TypeError: value is not iterable` (the SDK-style
/// `oV = class { [Symbol.asyncIterator]() { return this.iterator() } }`
/// stream wrapper in a large esbuild-bundled CLI app is the canonical case).
///
/// Returns `Ok(None)` when the method's key is not a well-known-symbol
/// computed key at all.
/// Does `lower_well_known_computed_method` claim this method?
///
/// `generic_computed_member_key` MUST agree with this. When it does not, a
/// well-known-symbol method falls through to the generic computed-member path
/// and loses the lifting/renaming the runtime resolves it by — the method is
/// then simply not there, and JS falls back (e.g. `toString()` instead of
/// `[Symbol.toPrimitive]`).
///
/// #9226 hand-copied a SUBSET of these conditions into that function, listing
/// only `iterator`/`hasInstance`/`toStringTag`, which silently dropped
/// `toPrimitive`, `asyncIterator`, `dispose` and `asyncDispose`. Both callers
/// ask THIS function so the two lists cannot drift apart again.
/// The property key of a computed class key that is a string or number
/// literal (`["foo"]`, `[0]`, `[1e3]` = "1000"): the member is an ordinary
/// named member, the same member as `foo() {}`.
pub(crate) fn literal_computed_key(expr: &ast::Expr) -> Option<String> {
    match expr {
        ast::Expr::Lit(ast::Lit::Str(s)) => s.value.as_str().map(str::to_string),
        ast::Expr::Lit(ast::Lit::Num(n)) => Some(crate::lower::number_to_js_key(n.value)),
        ast::Expr::Paren(p) => literal_computed_key(&p.expr),
        _ => None,
    }
}

pub(crate) fn is_special_lowered_well_known(method: &ast::ClassMethod) -> bool {
    let ast::PropName::Computed(computed) = &method.key else {
        return false;
    };
    let Some(wk) = symbol_well_known_key(&computed.expr) else {
        return false;
    };
    match wk {
        // the @@iterator generator wrapper (#5128) — handled inline by both
        // class paths rather than through the shared helper below
        "iterator" => method.function.is_generator && !method.is_static,
        // A real computed static member retains its lexical class captures.
        "hasInstance" => false,
        // Every other well-known symbol (toStringTag, toPrimitive, asyncIterator, dispose,
        // asyncDispose, ...) is an ordinary member keyed by the symbol: the
        // generic computed path with a known key (`ClassComputedMember::known_symbol`).
        _ => false,
    }
}

pub(crate) fn lower_well_known_computed_method(
    _ctx: &mut LoweringContext,
    method: &ast::ClassMethod,
    _class_name: &str,
) -> anyhow::Result<Option<WellKnownComputedMethod>> {
    let ast::PropName::Computed(computed) = &method.key else {
        return Ok(None);
    };
    if symbol_well_known_key(&computed.expr).is_none() {
        return Ok(None);
    }
    // A well-known-symbol member is not a string-named member: the computed
    // member path (`generic_computed_member_key`) lowers it.
    Ok(Some(WellKnownComputedMethod::Unsupported))
}

/// #9106: whether a multi-declarator lexical `for` head may keep its FIRST
/// declarator in the loop's own `For::init` slot while the remaining
/// declarators are hoisted into the loop-scoped prelude.
///
/// The prelude runs before `For::init`, so that split evaluates the tail
/// declarators before the first one — the reordering #9062 removed to
/// preserve source-order semantics. The reorder is provably unobservable
/// when:
/// - the first declarator is a plain identifier binding,
/// - its initializer is a pure literal (no reads, no writes, no effects, a
///   value independent of the tail declarators), and
/// - no tail declarator mentions the first binding's name anywhere in its
///   pattern or initializer, so neither the value nor the TDZ state of the
///   first binding can be observed early and no closure can capture it.
///
/// Keeping the counter's `let i = 0` in `For::init` is what the versioned
/// counted-loop matchers key on (`for (let i = 0, len = arr.length; i < len;
/// i++)` — the wolf-ecs scan idiom), so this carve-out restores their fast
/// clones for the classic shape while every order-observable head stays on
/// the #9062 prelude path.
pub fn for_head_first_decl_keeps_init_slot(decls: &[ast::VarDeclarator]) -> bool {
    use swc_ecma_visit::{Visit, VisitWith};
    let Some((first, tail)) = decls.split_first() else {
        return false;
    };
    let ast::Pat::Ident(first_ident) = &first.name else {
        return false;
    };
    if !matches!(first.init.as_deref(), Some(ast::Expr::Lit(_))) {
        return false;
    }
    struct Mentions<'a> {
        sym: &'a str,
        found: bool,
    }
    impl Visit for Mentions<'_> {
        fn visit_ident(&mut self, ident: &ast::Ident) {
            if ident.sym.as_ref() == self.sym {
                self.found = true;
            }
        }
    }
    let mut mentions = Mentions {
        sym: first_ident.id.sym.as_ref(),
        found: false,
    };
    for decl in tail {
        decl.visit_with(&mut mentions);
    }
    !mentions.found
}
