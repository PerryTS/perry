//! Reads of another module's `const` as reads of a local of this module.
//!
//! An import binding and the exporter's binding are one binding (ECMA-262
//! 16.2.1.7). Where the whole-program facts prove which `const` an import
//! names (`perry_wpfacts` `imported_consts`), the read
//! `ExternFuncRef(name)` becomes `LocalGet(id)`, and `Module::imported_globals`
//! says which module global of the program backs `id`. Every lowering of a
//! module-scope binding then serves the import too.
//!
//! An import binding is never assigned (16.2.1.7.3.1 CreateImportBinding), so
//! only reads are rewritten. A store through the value, `name.k = v`, names
//! the binding as a read.

use std::collections::HashMap;

use crate::ir::{Decorator, Expr, Function, Module, Param, Stmt};
use crate::types::{LocalId, Type};

/// Local `id` of the module that holds this is binding `origin` of the
/// module named `module`.
#[derive(Clone, Debug, PartialEq)]
pub struct ImportedGlobal {
    pub id: LocalId,
    pub module: String,
    pub origin: LocalId,
    /// The binding's declared type, as far as it means the same in both
    /// modules (`portable_type`).
    pub ty: Type,
}

/// `ty` without the parts another module's scope would resolve: a type name
/// is `Any` here.
pub fn portable_type(ty: &Type) -> Type {
    match ty {
        Type::Number | Type::Int32 | Type::Boolean | Type::Null | Type::Void => ty.clone(),
        Type::Array(of) => Type::Array(Box::new(portable_type(of))),
        _ => Type::Any,
    }
}

/// Make every read of import `name` of `module` a read of local `ids[name]`.
/// Returns the number of reads rewritten.
pub fn link_imports(module: &mut Module, ids: &HashMap<String, LocalId>) -> usize {
    if ids.is_empty() {
        return 0;
    }
    let mut w = Link { ids, count: 0 };
    w.stmts(&mut module.init);
    for global in &mut module.globals {
        w.each(global.init.as_mut());
    }
    for f in &mut module.functions {
        w.function(f);
    }
    for c in &mut module.classes {
        w.each(c.extends_expr.as_deref_mut());
        w.decorators(&mut c.decorators);
        for field in c.fields.iter_mut().chain(c.static_fields.iter_mut()) {
            w.each(field.key_expr.as_mut());
            w.each(field.init.as_mut());
            w.decorators(&mut field.decorators);
        }
        for f in c
            .constructor
            .iter_mut()
            .chain(c.methods.iter_mut())
            .chain(c.getters.iter_mut().map(|(_, f)| f))
            .chain(c.setters.iter_mut().map(|(_, f)| f))
            .chain(c.static_methods.iter_mut())
        {
            w.function(f);
        }
        for member in &mut c.computed_members {
            w.expr(&mut member.key_expr);
            w.function(&mut member.function);
        }
    }
    w.count
}

struct Link<'a> {
    ids: &'a HashMap<String, LocalId>,
    count: usize,
}

impl Link<'_> {
    fn each<'e>(&mut self, exprs: impl IntoIterator<Item = &'e mut Expr>) {
        for e in exprs {
            self.expr(e);
        }
    }

    fn function(&mut self, f: &mut Function) {
        self.decorators(&mut f.decorators);
        self.params(&mut f.params);
        self.stmts(&mut f.body);
    }

    fn params(&mut self, params: &mut [Param]) {
        for p in params {
            self.each(p.default.as_mut());
            self.decorators(&mut p.decorators);
        }
    }

    fn decorators(&mut self, ds: &mut [Decorator]) {
        for d in ds {
            self.each(&mut d.args);
        }
    }

    fn stmts(&mut self, ss: &mut [Stmt]) {
        for s in ss {
            self.stmt(s);
        }
    }

    fn stmt(&mut self, s: &mut Stmt) {
        match s {
            Stmt::Let { init, .. } => self.each(init.as_mut()),
            Stmt::Expr(e) | Stmt::Throw(e) => self.expr(e),
            Stmt::Return(e, _) => self.each(e.as_mut()),
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.expr(condition);
                self.stmts(then_branch);
                self.stmts(else_branch.as_deref_mut().unwrap_or_default());
            }
            Stmt::While { condition, body } | Stmt::DoWhile { body, condition } => {
                self.expr(condition);
                self.stmts(body);
            }
            Stmt::For {
                init,
                condition,
                update,
                body,
            } => {
                if let Some(i) = init {
                    self.stmt(i);
                }
                self.each(condition.as_mut());
                self.each(update.as_mut());
                self.stmts(body);
            }
            Stmt::Labeled { body, .. } => self.stmt(body),
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                self.stmts(body);
                if let Some(c) = catch {
                    self.stmts(&mut c.body);
                }
                self.stmts(finally.as_deref_mut().unwrap_or_default());
            }
            Stmt::Switch {
                discriminant,
                cases,
                ..
            } => {
                self.expr(discriminant);
                for c in cases {
                    self.each(c.test.as_mut());
                    self.stmts(&mut c.body);
                }
            }
            Stmt::PreallocateBoxes(_)
            | Stmt::PreallocateTdzBoxes(_)
            | Stmt::ReleaseBoxes(_)
            | Stmt::Break
            | Stmt::Continue
            | Stmt::LabeledBreak(_)
            | Stmt::LabeledContinue(_) => {}
        }
    }

    fn expr(&mut self, e: &mut Expr) {
        match e {
            Expr::ExternFuncRef { name, .. } => {
                if let Some(&id) = self.ids.get(name) {
                    *e = Expr::LocalGet(id);
                    self.count += 1;
                }
            }
            Expr::Closure { params, body, .. } => {
                self.params(params);
                self.stmts(body);
            }
            // Another agent runs the closure. A module global of this module
            // is refused there when it holds a heap value (`perry_codegen`
            // `closure_analysis`); the import keeps its own read.
            Expr::NativeMethodCall {
                module,
                object,
                args,
                ..
            } if module == "perry/thread" => {
                self.each(object.as_deref_mut());
                for a in args {
                    if !matches!(a, Expr::Closure { .. }) {
                        self.expr(a);
                    }
                }
            }
            _ => crate::walker::walk_expr_children_mut(e, &mut |c| self.expr(c)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_type_name_does_not_cross_modules() {
        let points = Type::Array(Box::new(Type::Named("Point".into())));
        assert_eq!(
            portable_type(&points),
            Type::Array(Box::new(Type::Any)),
            "the importer may declare another Point"
        );
        let numbers = Type::Array(Box::new(Type::Number));
        assert_eq!(portable_type(&numbers), numbers);
    }
}
