//! Conservative free-variable scan for nested generator declarations.
//!
//! A nested `function*` declaration that references any enclosing-scope local
//! must be lowered as a generator `Expr::Closure` (so the closure-aware
//! generator transform threads its captures into the synthesized step
//! closures) rather than hoisted to a capture-less top-level `Function`.
//! Otherwise the free variables forward into the step closures as nullish
//! values (`Cannot convert undefined or null to object` when the body indexes
//! them) — the path-to-regexp `lexer`/`SIMPLE_TOKENS` failure.
//!
//! The scan collects every identifier reference in the function's parameter
//! list and body (over-approximating: collecting an extra name only routes
//! through the closure path, which is always correct), then asks
//! `ctx.lookup_local` whether any of them resolves to a live enclosing local.
//! Identifiers bound *inside* the body (params, inner declarations) are not in
//! the enclosing scope, so `lookup_local` only returns `Some` for genuine
//! outer captures.

use super::*;

/// The nested `function*` declarations of a function body whose binding can be
/// read before the declaration's own position in the text. They must be bound
/// at function entry, through the closure path (see `lower_body_stmt`'s FnDecl
/// arm): the top-level path binds the name only where the declaration stands.
///
/// Two kinds of statement read it early: one that stands before the
/// declaration, and another function declaration of the body wherever it
/// stands, since that one is hoisted and can be called first
/// (`return run(); function* g() {} function run() { return g(); }`).
///
/// Of several declarations of one name the last is the value from entry on, so
/// a statement between them reads it early as well.
pub(crate) fn forward_referenced_nested_generators(
    stmts: &[ast::Stmt],
) -> std::collections::HashSet<String> {
    let mut declared: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    for (index, stmt) in stmts.iter().enumerate() {
        if let ast::Stmt::Decl(ast::Decl::Fn(decl)) = stmt {
            if decl.function.is_generator && decl.function.body.is_some() {
                declared.insert(decl.ident.sym.as_ref(), index);
            }
        }
    }
    let mut forward = std::collections::HashSet::new();
    if declared.is_empty() {
        return forward;
    }
    for (index, stmt) in stmts.iter().enumerate() {
        let own_name = match stmt {
            ast::Stmt::Decl(ast::Decl::Fn(decl)) => Some(decl.ident.sym.as_ref()),
            _ => None,
        };
        let mut names = std::collections::HashSet::new();
        crate::lower_decl::cic_stmt(stmt, true, &mut names);
        for name in names {
            // A call of itself inside its body runs after it is bound.
            if own_name == Some(name.as_str()) {
                continue;
            }
            if declared
                .get(name.as_str())
                .is_some_and(|&at| own_name.is_some() || index < at)
            {
                forward.insert(name);
            }
        }
    }
    forward
}

/// Does this nested generator reference any identifier bound in an enclosing
/// (outer) scope? Everything that runs when it is called counts: the body and
/// the parameter list (a default naming an outer binding, a computed name in
/// a destructuring pattern), which `function* read(value = C)` relies on.
pub(super) fn nested_generator_references_outer_locals(
    ctx: &LoweringContext,
    func: &ast::Function,
    own_name: &str,
) -> bool {
    if func.body.is_none() {
        return false;
    }
    // The generator's own name (for self-recursion) and its parameters bind
    // inside the function, not the enclosing scope — exclude them so a purely
    // self-recursive generator (e.g. path-to-regexp `flatten`) is NOT treated
    // as capturing. (Function declarations are hoisted, so a pre-scan may have
    // already registered the own name as a local; without this exclusion the
    // self-reference would force the closure path and lose hoisting.)
    let mut bound: std::collections::HashSet<String> = std::collections::HashSet::new();
    bound.insert(own_name.to_string());
    for p in &func.params {
        collect_pat_bound_names(&p.pat, &mut bound);
    }

    let mut names = std::collections::HashSet::new();
    crate::lower_decl::cic_function(func, &mut names);
    names
        .iter()
        .any(|n| !bound.contains(n) && ctx.lookup_local(n).is_some())
}

fn collect_pat_bound_names(pat: &ast::Pat, out: &mut std::collections::HashSet<String>) {
    match pat {
        ast::Pat::Ident(i) => {
            out.insert(i.id.sym.to_string());
        }
        ast::Pat::Array(a) => {
            for e in a.elems.iter().flatten() {
                collect_pat_bound_names(e, out);
            }
        }
        ast::Pat::Rest(r) => collect_pat_bound_names(&r.arg, out),
        ast::Pat::Object(o) => {
            for p in &o.props {
                match p {
                    ast::ObjectPatProp::KeyValue(kv) => collect_pat_bound_names(&kv.value, out),
                    ast::ObjectPatProp::Assign(a) => {
                        out.insert(a.key.sym.to_string());
                    }
                    ast::ObjectPatProp::Rest(r) => collect_pat_bound_names(&r.arg, out),
                }
            }
        }
        ast::Pat::Assign(a) => collect_pat_bound_names(&a.left, out),
        _ => {}
    }
}
