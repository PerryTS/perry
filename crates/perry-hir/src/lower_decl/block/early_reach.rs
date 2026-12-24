//! Which `let`/`const` and class declarations of a statement list a closure
//! can reach before they run.
//!
//! A function declaration is hoisted, so a binding it names is
//! forward-captured wherever the declaration stands. It can only run once
//! something names the function, though. In the common shape
//!
//! ```js
//! let state; function set(v) { state = v } ... set(1)
//! ```
//!
//! nothing before `let state` names `set`, so the store in it never meets the
//! dead zone and needs no check.

use std::collections::{HashMap, HashSet};

use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitWith};

use super::{
    cic_expr, cic_pat, cic_stmt, collect_pat_forward_idents, hoisted_fn_decl_refs, reads_class,
};

/// Has any code so far named a function declaration of the list?
struct Mentions {
    functions: HashSet<String>,
    found: bool,
}

impl Visit for Mentions {
    fn visit_ident(&mut self, ident: &ast::Ident) {
        // A direct eval can name anything.
        self.found |= self.functions.contains(ident.sym.as_ref()) || ident.sym == *"eval";
    }
}

/// The declared identifiers, by offset, of `stmts`' own `let`s and `const`s
/// that a closure created earlier, or a function declaration named earlier,
/// refers to.
pub(crate) fn early_reached_decls(stmts: &[ast::Stmt]) -> HashSet<u32> {
    let mut reached = HashSet::new();
    let lexical = |stmt: &ast::Stmt| matches!(stmt, ast::Stmt::Decl(ast::Decl::Var(decl)) if decl.kind != ast::VarDeclKind::Var);
    if !stmts.iter().any(lexical) {
        return reached;
    }
    let hoisted_refs = hoisted_fn_decl_refs(stmts);
    let mut mentions = Mentions {
        functions: stmts
            .iter()
            .filter_map(|stmt| match stmt {
                ast::Stmt::Decl(ast::Decl::Fn(decl)) => Some(decl.ident.sym.to_string()),
                _ => None,
            })
            .collect(),
        found: false,
    };
    // What the closures created so far refer to.
    let mut created = HashSet::new();
    for stmt in stmts {
        match stmt {
            ast::Stmt::Decl(ast::Decl::Fn(_)) => continue,
            ast::Stmt::Decl(ast::Decl::Var(var_decl)) if lexical(stmt) => {
                for decl in &var_decl.decls {
                    if let Some(init) = &decl.init {
                        cic_expr(init, false, &mut created);
                    }
                    cic_pat(&decl.name, &mut created);
                    decl.visit_with(&mut mentions);
                    let mut idents = Vec::new();
                    collect_pat_forward_idents(&decl.name, &mut idents);
                    for (name, span_lo) in idents {
                        if created.contains(&name)
                            || (mentions.found && hoisted_refs.contains(&name))
                        {
                            reached.insert(span_lo);
                        }
                    }
                }
            }
            _ => {
                cic_stmt(stmt, false, &mut created);
                if !mentions.found {
                    stmt.visit_with(&mut mentions);
                }
            }
        }
    }
    reached
}

/// The function declarations of a list that the code so far can have run.
struct Runnable {
    /// What each function declaration that has not been named yet refers to.
    unnamed: HashMap<String, HashSet<String>>,
    /// What the named ones, and the functions they name, refer to.
    refs: HashSet<String>,
    /// What the exports object holds: code that names it can run them.
    exported: Vec<String>,
}

/// Is `member` a property of `exports` or `module.exports`, or the latter?
fn is_commonjs_exports(member: &ast::MemberExpr) -> bool {
    let is_module_exports = |member: &ast::MemberExpr| {
        member.obj.is_ident_ref_to("module") && member.prop.is_ident_with("exports")
    };
    member.obj.is_ident_ref_to("exports")
        || is_module_exports(member)
        || member.obj.as_member().is_some_and(is_module_exports)
}

impl Runnable {
    fn name(&mut self, function: &str) {
        let mut pending = vec![function.to_string()];
        while let Some(function) = pending.pop() {
            if matches!(function.as_str(), "exports" | "module") {
                pending.append(&mut self.exported);
            }
            if let Some(refs) = self.unnamed.remove(&function) {
                pending.extend(refs.iter().cloned());
                self.refs.extend(refs);
            }
        }
    }
}

impl Visit for Runnable {
    fn visit_ident(&mut self, ident: &ast::Ident) {
        if ident.sym == *"eval" {
            for refs in std::mem::take(&mut self.unnamed).into_values() {
                self.refs.extend(refs);
            }
        }
        self.name(ident.sym.as_ref());
    }

    // `exports.make = make` runs nothing: compiled CommonJS starts with such
    // stores, and each would cost the classes of the module their static form.
    // Any other object can have a setter that runs the function.
    fn visit_assign_expr(&mut self, assign: &ast::AssignExpr) {
        if let ast::AssignTarget::Simple(ast::SimpleAssignTarget::Member(member)) = &assign.left {
            if is_commonjs_exports(member) {
                member.prop.visit_with(self);
                match assign.right.as_ident() {
                    Some(function) => self.exported.push(function.sym.to_string()),
                    None => assign.right.visit_with(self),
                }
                return;
            }
        }
        assign.visit_children_with(self);
    }

    // A class member runs after its class is defined, and names a later class
    // of the list statically (`forward_class_bindings`).
    fn visit_constructor(&mut self, _: &ast::Constructor) {}
    fn visit_class_method(&mut self, method: &ast::ClassMethod) {
        method.key.visit_with(self);
    }
    fn visit_private_method(&mut self, _: &ast::PrivateMethod) {}
}

/// The declared identifiers, by offset, of `stmts`' own classes that a
/// function declaration named earlier refers to.
pub(super) fn early_reached_classes(stmts: &[ast::Stmt]) -> HashSet<u32> {
    let mut reached = HashSet::new();
    let is_class = |stmt: &ast::Stmt| matches!(stmt, ast::Stmt::Decl(ast::Decl::Class(_)));
    if !stmts.iter().any(is_class) {
        return reached;
    }
    let mut runnable = Runnable {
        unnamed: HashMap::new(),
        refs: HashSet::new(),
        exported: Vec::new(),
    };
    for stmt in stmts {
        if let ast::Stmt::Decl(ast::Decl::Fn(decl)) = stmt {
            let mut refs = HashSet::new();
            cic_stmt(stmt, false, &mut refs);
            runnable.unnamed.insert(decl.ident.sym.to_string(), refs);
        }
    }
    if runnable.unnamed.is_empty() {
        return reached;
    }
    for stmt in stmts {
        match stmt {
            ast::Stmt::Decl(ast::Decl::Fn(_)) => continue,
            ast::Stmt::Decl(ast::Decl::Class(decl)) => {
                if reads_class(&runnable.refs, decl.ident.sym.as_ref()) {
                    reached.insert(decl.ident.span.lo.0);
                }
            }
            _ => {}
        }
        stmt.visit_with(&mut runnable);
    }
    reached
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_reached(before_the_class: &str) -> bool {
        let source = format!("{before_the_class}; class P {{}} function make() {{ return P; }}");
        let module = perry_parser::parse_typescript(&source, "reach.ts").unwrap();
        let stmts: Vec<ast::Stmt> = module
            .body
            .into_iter()
            .filter_map(|item| item.stmt())
            .collect();
        !early_reached_classes(&stmts).is_empty()
    }

    /// Only a store on the CommonJS exports object cannot run the function.
    #[test]
    fn a_store_on_an_object_with_a_setter_reaches_the_class() {
        for store in [
            "obj.prop = make",
            "obj[key] = make",
            "a.b.c = make",
            "C.run = make",
            "exports.make = make; exports.make()",
            "module.exports = make; use(module)",
        ] {
            assert!(is_reached(store), "{store}");
        }
        for store in [
            "exports.make = make",
            "module.exports = make",
            "module.exports.make = make",
            "exports.a = exports.b = make",
            "obj.prop = other",
        ] {
            assert!(!is_reached(store), "{store}");
        }
    }
}
