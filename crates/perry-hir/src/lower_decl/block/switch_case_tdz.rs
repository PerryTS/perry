//! #11826: dead zone for `let`/`const` declared in a `switch` case.
//!
//! Every case of a switch shares one lexical scope, but control enters at the
//! matching case and skips the declarations of the cases before it. A binding
//! declared in case `i` is visible in every later case (and in their tests),
//! where it can be read before its declaration ever ran:
//!
//! ```js
//! switch (k) { case 0: let x = 1; break; case 1: x; }  // k = 1: ReferenceError
//! ```
//!
//! Such a binding gets the TDZ-seeded cell the forward-capture path already
//! gives a binding a closure can read early, so every read of it checks, and
//! every store ([`LoweringContext::guard_store`]).
//! So does a binding that a closure or a class of an earlier case names: the
//! function can exist before the declaration runs.
//! A binding neither names is untouched.
//!
//! A class declared in a case is such a binding when a later case names it, and
//! follows `forward_class_bindings`, across the cases, when a closure or a class
//! member of an earlier case does.

use std::collections::HashSet;

use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitWith};

use super::forward_class_bindings::{mark_pending, read_before_declared};
use crate::lower::LoweringContext;

/// Register the case-declared `let`/`const` bindings that a later case, or a
/// function of an earlier case, names. Call
/// before the cases' `rebind_nested_forward_scope_lets`, which then allocates
/// their cells at switch entry.
pub(crate) fn register_switch_case_tdz_lets(ctx: &mut LoweringContext, cases: &[ast::SwitchCase]) {
    struct Names(HashSet<String>);
    impl Visit for Names {
        fn visit_ident(&mut self, ident: &ast::Ident) {
            self.0.insert(ident.sym.to_string());
        }
    }
    // `later[i]`: every identifier the cases after `i` mention (a superset of
    // the references; an extra name only costs a cell).
    let mut later: Vec<HashSet<String>> = vec![HashSet::new(); cases.len() + 1];
    for index in (0..cases.len()).rev() {
        let mut names = Names(later[index + 1].clone());
        if let Some(test) = &cases[index].test {
            test.visit_with(&mut names);
        }
        for stmt in &cases[index].cons {
            stmt.visit_with(&mut names);
        }
        later[index] = names.0;
    }
    // What the functions of the cases before this one mention.
    // A function declaration of any case exists from the start.
    let mut captured: HashSet<String> = HashSet::new();
    // What they read as a class binding, and the same with class members.
    let mut class_reads: HashSet<String> = HashSet::new();
    let mut member_reads: HashSet<String> = HashSet::new();
    for case in cases {
        captured.extend(super::hoisted_fn_decl_refs(&case.cons));
        for stmt in &case.cons {
            if matches!(stmt, ast::Stmt::Decl(ast::Decl::Fn(_))) {
                super::class_binding_reads_stmt(stmt, &mut class_reads);
            }
        }
    }
    for (index, case) in cases.iter().enumerate() {
        let after = &later[index + 1];
        let mut captured_here = HashSet::new();
        for stmt in &case.cons {
            super::cic_stmt(stmt, false, &mut captured_here);
        }
        for stmt in &case.cons {
            if let ast::Stmt::Decl(ast::Decl::Class(class_decl)) = stmt {
                let span_lo = class_decl.ident.span.lo.0;
                // A later case can run without this one.
                let skippable = after.contains(class_decl.ident.sym.as_ref());
                if (skippable || read_before_declared(ctx, class_decl, &class_reads, &member_reads))
                    && !ctx.lexical_forward_decls.contains_key(&span_lo)
                {
                    let id = ctx.fresh_local();
                    ctx.var_hoisted_ids.insert(id);
                    ctx.tdz_forward_ids.insert(id);
                    ctx.nested_forward_scope_ids.insert(id);
                    ctx.lexical_forward_decls.insert(span_lo, id);
                    if skippable {
                        ctx.switch_case_tdz_ids.insert(id);
                    } else {
                        mark_pending(ctx, id, class_decl);
                    }
                }
            }
            super::class_binding_reads_stmt(stmt, &mut class_reads);
            super::cic_stmt(stmt, false, &mut member_reads);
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
                if crate::lower::ambient::declarator_binds_nothing(var_decl, decl) {
                    continue;
                }
                let mut binding_idents: Vec<(String, u32)> = Vec::new();
                super::collect_pat_forward_idents(&decl.name, &mut binding_idents);
                for (name, span_lo) in binding_idents {
                    if !after.contains(&name) && !captured.contains(&name) {
                        continue;
                    }
                    if let Some(&id) = ctx.lexical_forward_decls.get(&span_lo) {
                        ctx.switch_case_tdz_ids.insert(id);
                        continue;
                    }
                    let id = ctx.fresh_local();
                    ctx.mark_forward_lexical(id, var_decl.kind, span_lo);
                    ctx.switch_case_tdz_ids.insert(id);
                    ctx.nested_forward_scope_ids.insert(id);
                    ctx.lexical_forward_decls.insert(span_lo, id);
                }
            }
        }
        captured.extend(captured_here);
    }
}
