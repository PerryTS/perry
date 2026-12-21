//! R-CJS-FLAT: which wrapped CommonJS modules the wrap emits flat.
//!
//! In a program whose CommonJS closed-world bit holds
//! (`perry_hir::program_is_cjs_closed`), every factory runs exactly once,
//! from its IIFE: the reload paths that would call it again live in the
//! `if (__perry_cjs_open())` arms `cjs_link::resolve_open_sites` deletes. The
//! wrap then emits the body at module scope with no factory (the #4933 form),
//! so the factory's locals are module bindings: classes are module-scope
//! declarations, functions are module functions.
//!
//! The flat form is chosen per module at compile time, when the body means
//! the same at module scope as in the factory:
//!  E1 no top-level `return` (`source_has_top_level_return`);
//!  E2 no top-level `this`, `arguments` or `new.target`
//!     (`end_exports::top_level_receiver_uses`): the factory's call receiver
//!     and arguments have no module-scope counterpart;
//!  E3 the body declares no name the module scope already binds or reads
//!     outside the body ([`body_collides`]).
//! Any other module keeps the factory text.
use std::collections::HashSet;
use std::path::Path;
use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitWith};

fn parse(text: &str, path: &Path, stem: &str) -> Option<ast::Module> {
    perry_parser::parse_typescript(text, &super::analysis_filename(path, stem)).ok()
}

/// E2 on the module's source. A source that does not parse stays a factory.
pub(super) fn reads_top_level_receiver(source: &str, path: &Path) -> bool {
    parse(source, path, "flat").is_none_or(|m| super::end_exports::top_level_receiver_uses(&m))
}

/// Names a scope binds: every binding outside functions and class bodies,
/// and every function and class declaration's name. A `let` in a nested
/// block counts too (a superset: it can only keep a module a factory).
#[derive(Default)]
struct Declared {
    names: HashSet<String>,
    depth: u32,
}

impl Visit for Declared {
    fn visit_binding_ident(&mut self, b: &ast::BindingIdent) {
        if self.depth == 0 {
            self.names.insert(b.id.sym.to_string());
        }
        b.visit_children_with(self);
    }
    fn visit_fn_decl(&mut self, f: &ast::FnDecl) {
        if self.depth == 0 {
            self.names.insert(f.ident.sym.to_string());
        }
        f.visit_children_with(self);
    }
    fn visit_class_decl(&mut self, c: &ast::ClassDecl) {
        if self.depth == 0 {
            self.names.insert(c.ident.sym.to_string());
        }
        c.visit_children_with(self);
    }
    fn visit_import_specifier(&mut self, s: &ast::ImportSpecifier) {
        let local = match s {
            ast::ImportSpecifier::Named(n) => &n.local,
            ast::ImportSpecifier::Default(d) => &d.local,
            ast::ImportSpecifier::Namespace(n) => &n.local,
        };
        self.names.insert(local.sym.to_string());
    }
    fn visit_function(&mut self, f: &ast::Function) {
        self.depth += 1;
        f.visit_children_with(self);
        self.depth -= 1;
    }
    fn visit_arrow_expr(&mut self, a: &ast::ArrowExpr) {
        self.depth += 1;
        a.visit_children_with(self);
        self.depth -= 1;
    }
    fn visit_class(&mut self, c: &ast::Class) {
        self.depth += 1;
        c.visit_children_with(self);
        self.depth -= 1;
    }
}

/// Identifiers a text reads that it does not bind anywhere: the free names
/// of the wrapper's module-scope code (`globalThis`, its `__perry_*` support
/// names, the import locals it reads).
#[derive(Default)]
struct Idents {
    read: HashSet<String>,
    bound: HashSet<String>,
}

impl Visit for Idents {
    fn visit_ident(&mut self, id: &ast::Ident) {
        self.read.insert(id.sym.to_string());
    }
    fn visit_binding_ident(&mut self, b: &ast::BindingIdent) {
        self.bound.insert(b.id.sym.to_string());
        b.visit_children_with(self);
    }
}

/// E3: does `body` (the module's body as the wrap emits it) declare, at its
/// top level, a name the flat form's module scope binds or reads outside the
/// body? `module_scope` is the wrapper's module-scope code before the body
/// (imports, link declarations, import aliases); after the body the flat
/// form binds `_cjs` and the `__cjsexp_*` snapshots, and reads only those,
/// `__cjs_module` (the preamble's, in the body's scope in both forms),
/// `__perry_*` support names, import locals (declared in `module_scope`) and
/// the body's own exported bindings, so no body declaration changes what the
/// code after the body reads. The hoisted class block
/// is not part of it: its classes were cut from the body, its helper copies
/// are the body's own capture-free functions, and the hoist admits no class
/// that reads a binding of the body. The preamble shares the body's scope in
/// both forms. A text that does not parse keeps the module a factory.
pub(super) fn body_collides(body: &str, module_scope: &str, path: &Path) -> bool {
    let (Some(body), Some(scope)) = (
        parse(body, path, "flatbody"),
        parse(module_scope, path, "flatscope"),
    ) else {
        return true;
    };
    let mut declared = Declared::default();
    body.visit_with(&mut declared);
    let mut scope_declared = Declared::default();
    scope.visit_with(&mut scope_declared);
    let mut scope_idents = Idents::default();
    scope.visit_with(&mut scope_idents);
    declared.names.iter().any(|n| {
        n == "_cjs"
            || n.starts_with("__cjsexp_")
            || n.starts_with("__perry_")
            || scope_declared.names.contains(n)
            || (scope_idents.read.contains(n) && !scope_idents.bound.contains(n))
    })
}
