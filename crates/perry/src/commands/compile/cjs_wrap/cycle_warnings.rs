//! Node's warning for a property that is read from the exports of a module
//! that is required back while it runs, before it has the property.
//!
//! Node gives such exports a prototype that warns at every read of a missing
//! name (`getExportsForCircularRequire` in lib/internal/modules/cjs/loader.js).
//! Here the `require` itself warns: for the names the requiring module reads
//! while it runs, those the exports do not have at that moment.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitWith};

/// The module-scope helper of a wrapper whose edges can warn. The exports Node
/// leaves alone: a Proxy, an object with another prototype than
/// `Object.prototype` (a function, a class, an array), and what a transpiled
/// ES module marked with `__esModule`.
pub(super) const HELPER: &str = r#"import { isProxy as __perry_cjs_is_proxy } from 'node:util/types';
function __perry_cjs_warn_missing(required, names) {
    if (!required || __perry_cjs_is_proxy(required) || Object.getPrototypeOf(required) !== Object.prototype || required.__esModule) return;
    for (const name of names) if (!(name in required)) globalThis.process?.emitWarning?.("Accessing non-existent property '" + name + "' of module exports inside circular dependency");
}
"#;

/// The names `source` reads from the exports of each module of `specifiers`
/// while it runs, in the order of the first read. Those the exports have by
/// then are among them: only the running program knows which.
pub(super) fn names_read(
    source: &str,
    path: &Path,
    specifiers: &HashSet<String>,
) -> HashMap<String, Vec<String>> {
    if specifiers.is_empty() {
        return HashMap::new();
    }
    let Ok(module) = perry_parser::parse_typescript_with_warnings(
        source,
        &super::analysis_filename(path, "cycle"),
        &mut Vec::new(),
    ) else {
        return HashMap::new();
    };
    let mut reads = Reads {
        specifiers,
        aliases: super::extract_requires::extract_require_aliases_with_ranges(source)
            .into_iter()
            .map(|(alias, specifier, _)| (alias, specifier))
            .collect(),
        of: HashMap::new(),
    };
    module.visit_with(&mut reads);
    reads
        .of
        .into_iter()
        .map(|(specifier, mut of)| {
            // Each call warns, and not every one is read from.
            if of.calls > 1 {
                of.names.retain(|name| !of.direct.contains(name));
            }
            (specifier, of.names)
        })
        .collect()
}

struct Reads<'s> {
    specifiers: &'s HashSet<String>,
    /// The variables that hold what a `require` returned, with its specifier.
    aliases: HashMap<String, String>,
    of: HashMap<String, ReadsOf>,
}

/// What the module does with the exports of one target.
#[derive(Default)]
struct ReadsOf {
    calls: usize,
    names: Vec<String>,
    /// Those first read from the call itself, not from a variable.
    direct: HashSet<String>,
    stored: HashSet<String>,
}

impl Reads<'_> {
    /// The specifier of a `require` call.
    fn required(&self, call: &ast::CallExpr) -> Option<String> {
        let ast::Callee::Expr(callee) = &call.callee else {
            return None;
        };
        let [argument] = call.args.as_slice() else {
            return None;
        };
        let ast::Expr::Lit(ast::Lit::Str(text)) = argument.expr.as_ref() else {
            return None;
        };
        callee
            .is_ident_ref_to("require")
            .then(|| text.value.to_string_lossy().into_owned())
            .filter(|specifier| self.specifiers.contains(specifier))
    }

    /// The target whose exports `expr` stands for, and whether it is the call.
    fn exports(&mut self, expr: &ast::Expr) -> Option<(&mut ReadsOf, bool)> {
        let (specifier, is_call) = match peel(expr) {
            ast::Expr::Ident(id) => (self.aliases.get(id.sym.as_str())?.clone(), false),
            ast::Expr::Call(call) => (self.required(call)?, true),
            _ => return None,
        };
        let known = self.specifiers.contains(&specifier);
        known.then(|| (self.of.entry(specifier).or_default(), is_call))
    }

    fn read(&mut self, from: &ast::Expr, name: Option<String>) {
        let (Some(name), Some((of, is_call))) = (name, self.exports(from)) else {
            return;
        };
        // Node asks every module for `__esModule`.
        if name == "__esModule" || of.stored.contains(&name) || of.names.contains(&name) {
            return;
        }
        if is_call {
            of.direct.insert(name.clone());
        }
        of.names.push(name);
    }
}

/// `expr` without parentheses.
fn peel(mut expr: &ast::Expr) -> &ast::Expr {
    while let ast::Expr::Paren(inner) = expr {
        expr = &inner.expr;
    }
    expr
}

fn name_of(member: &ast::MemberExpr) -> Option<String> {
    match &member.prop {
        ast::MemberProp::Ident(name) => Some(name.sym.to_string()),
        ast::MemberProp::Computed(key) => match peel(&key.expr) {
            ast::Expr::Lit(ast::Lit::Str(text)) => Some(text.value.to_string_lossy().into_owned()),
            _ => None,
        },
        ast::MemberProp::PrivateName(_) => None,
    }
}

impl Visit for Reads<'_> {
    // A function runs when it is called, which can be after the cycle.
    fn visit_function(&mut self, _: &ast::Function) {}
    fn visit_arrow_expr(&mut self, _: &ast::ArrowExpr) {}
    fn visit_constructor(&mut self, _: &ast::Constructor) {}
    fn visit_getter_prop(&mut self, _: &ast::GetterProp) {}
    fn visit_setter_prop(&mut self, _: &ast::SetterProp) {}
    fn visit_class_prop(&mut self, prop: &ast::ClassProp) {
        prop.key.visit_with(self);
        if prop.is_static {
            prop.value.visit_with(self);
        }
    }

    fn visit_call_expr(&mut self, call: &ast::CallExpr) {
        if let Some(specifier) = self.required(call) {
            self.of.entry(specifier).or_default().calls += 1;
        }
        // One that is called on the spot runs now, also through `.call`.
        if let ast::Callee::Expr(callee) = &call.callee {
            let callee = match peel(callee) {
                ast::Expr::Member(member)
                    if name_of(member).is_some_and(|name| name == "call" || name == "apply") =>
                {
                    peel(&member.obj)
                }
                callee => callee,
            };
            match callee {
                ast::Expr::Fn(function) => function.function.body.visit_with(self),
                ast::Expr::Arrow(arrow) => arrow.body.visit_with(self),
                _ => {}
            }
        }
        call.visit_children_with(self);
    }

    fn visit_member_expr(&mut self, member: &ast::MemberExpr) {
        member.visit_children_with(self);
        self.read(&member.obj, name_of(member));
    }

    fn visit_assign_expr(&mut self, assign: &ast::AssignExpr) {
        let ast::AssignTarget::Simple(ast::SimpleAssignTarget::Member(target)) = &assign.left
        else {
            assign.visit_children_with(self);
            return;
        };
        if assign.op != ast::AssignOp::Assign {
            assign.visit_children_with(self);
            return;
        }
        target.visit_children_with(self);
        assign.right.visit_with(self);
        if let Some((of, false)) = self.exports(&target.obj) {
            of.stored.extend(name_of(target));
        }
    }

    fn visit_unary_expr(&mut self, unary: &ast::UnaryExpr) {
        match peel(&unary.arg) {
            ast::Expr::Member(member) if unary.op == ast::UnaryOp::Delete => {
                member.visit_children_with(self)
            }
            _ => unary.visit_children_with(self),
        }
    }

    fn visit_var_declarator(&mut self, declarator: &ast::VarDeclarator) {
        if let (ast::Pat::Object(pattern), Some(init)) = (&declarator.name, &declarator.init) {
            for prop in &pattern.props {
                let name = match prop {
                    ast::ObjectPatProp::Assign(prop) => Some(prop.key.sym.to_string()),
                    ast::ObjectPatProp::KeyValue(prop) => match &prop.key {
                        ast::PropName::Ident(name) => Some(name.sym.to_string()),
                        ast::PropName::Str(text) => Some(text.value.to_string_lossy().into_owned()),
                        _ => None,
                    },
                    ast::ObjectPatProp::Rest(_) => None,
                };
                self.read(init, name);
            }
        }
        declarator.visit_children_with(self);
    }
}

#[cfg(test)]
mod tests {
    fn names(source: &str) -> Vec<String> {
        let specifiers = ["./b".to_string()].into();
        super::names_read(source, std::path::Path::new("/p/a.cjs"), &specifiers)
            .remove("./b")
            .unwrap_or_default()
    }

    #[test]
    fn a_name_counts_when_the_module_reads_it_as_it_runs() {
        for (source, expected) in [
            ("b.z; b['y']; if (b?.x) b.z;", "z y x"),
            ("b.x; b.__esModule; b[Symbol.iterator]; 'w' in b;", "x"),
            (
                "(function () { b.x; })(); (() => b.y)(); (function () { b.z; }).call(1);",
                "x y z",
            ),
            (
                "const f = () => b.x; function g() { return b.y; } class C { m() { b.z; } }",
                "",
            ),
            ("class C { static s = b.x; own = b.y; [b.z]() {} }", "x z"),
            ("b.x = 1; b.x; delete b.y; b.z += 1; b.v.w = 2;", "z v"),
            (
                "const { x, y: { deep }, 'z': z = 1, ...rest } = b;",
                "x y z",
            ),
        ] {
            let source = format!("const b = require('./b'); {source}");
            assert_eq!(names(&source).join(" "), expected, "{source}");
        }
    }

    #[test]
    fn a_name_read_from_the_call_counts_when_it_is_the_only_one() {
        assert_eq!(
            names("const { x } = require('./b'); require('./c').y;"),
            ["x"]
        );
        assert_eq!(names("require('./b').x();"), ["x"]);
        assert!(names("require('./b').x; require('./b').y;").is_empty());
    }
}
