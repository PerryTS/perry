//! `--source-root-target @entry`: baked module paths reach the program with
//! the run-time install root put in.
//!
//! Under `@entry` the compiler bakes every module path (`__dirname`,
//! `import.meta.*`, the CommonJS wrapper's cache keys and `module.filename`,
//! the `createRequire` base) as `perry_hir::source_remap::INSTALL_ROOT_MARK`
//! plus the path below the source root. This pass, the last before codegen,
//! makes each value that carries the mark the result of
//! `js_install_path_literal(<literal>)`, which puts in the directory of the
//! program's image (`perry-runtime` `install_root.rs`). A static property name
//! that carries the mark (`require.cache[<path>]` in the wrapper) becomes a
//! computed access with that value. Without `@entry` no literal carries the
//! mark and the pass changes nothing.

use perry_hir::ir::*;
use perry_hir::source_remap::is_install_relative;
use perry_hir::types::Type;
use perry_hir::walker::walk_expr_children_mut;

/// Rewrite every mark-carrying literal and property name of `module`.
pub fn resolve_install_paths(module: &mut Module) {
    visit_module(module, &mut resolve_expr);
}

/// Call `visit` on every top expression of `module`'s bodies, initializers and
/// computed keys (`visit` walks into it and into closures).
pub(crate) fn visit_module(module: &mut Module, visit: &mut impl FnMut(&mut Expr)) {
    for function in &mut module.functions {
        walk_stmts(&mut function.body, visit);
    }
    for class in &mut module.classes {
        if let Some(extends) = class.extends_expr.as_mut() {
            visit(extends);
        }
        for field in class
            .fields
            .iter_mut()
            .chain(class.static_fields.iter_mut())
        {
            if let Some(init) = field.init.as_mut() {
                visit(init);
            }
            if let Some(key) = field.key_expr.as_mut() {
                visit(key);
            }
        }
        for function in class
            .constructor
            .iter_mut()
            .chain(class.methods.iter_mut())
            .chain(class.static_methods.iter_mut())
            .chain(class.getters.iter_mut().map(|(_, f)| f))
            .chain(class.setters.iter_mut().map(|(_, f)| f))
        {
            walk_stmts(&mut function.body, visit);
        }
        for member in &mut class.computed_members {
            visit(&mut member.key_expr);
            walk_stmts(&mut member.function.body, visit);
        }
    }
    walk_stmts(&mut module.init, visit);
}

fn install_path(literal: String) -> Expr {
    Expr::Call {
        callee: Box::new(Expr::ExternFuncRef {
            name: "js_install_path_literal".to_string(),
            param_types: vec![Type::Any],
            return_type: Type::Any,
        }),
        args: vec![Expr::String(literal)],
        type_args: Vec::new(),
        byte_offset: 0,
        byte_end: 0,
        callee_text: None,
    }
}

fn resolve_expr(expr: &mut Expr) {
    if let Expr::Closure { body, .. } = expr {
        walk_stmts(body, &mut resolve_expr);
    }
    walk_expr_children_mut(expr, &mut resolve_expr);
    let replacement = match expr {
        Expr::String(s) if is_install_relative(s) => install_path(std::mem::take(s)),
        Expr::PropertyGet {
            object,
            property,
            byte_offset,
            byte_end,
        } if is_install_relative(property) => Expr::IndexGet {
            object: std::mem::replace(object, Box::new(Expr::Undefined)),
            index: Box::new(install_path(std::mem::take(property))),
            byte_offset: *byte_offset,
            byte_end: *byte_end,
            element_offset: 0,
        },
        Expr::PropertySet {
            object,
            property,
            value,
            byte_offset,
            byte_end,
        } if is_install_relative(property) => Expr::IndexSet {
            object: std::mem::replace(object, Box::new(Expr::Undefined)),
            index: Box::new(install_path(std::mem::take(property))),
            value: std::mem::replace(value, Box::new(Expr::Undefined)),
            byte_offset: *byte_offset,
            byte_end: *byte_end,
            element_offset: 0,
        },
        Expr::PropertyUpdate {
            object,
            property,
            op,
            prefix,
            strict,
            byte_offset,
            byte_end,
        } if is_install_relative(property) => Expr::IndexUpdate {
            object: std::mem::replace(object, Box::new(Expr::Undefined)),
            index: Box::new(install_path(std::mem::take(property))),
            op: *op,
            prefix: *prefix,
            strict: *strict,
            byte_offset: *byte_offset,
            byte_end: *byte_end,
            element_offset: 0,
        },
        _ => return,
    };
    *expr = replacement;
}

pub(crate) fn walk_stmts(stmts: &mut [Stmt], visit: &mut impl FnMut(&mut Expr)) {
    for stmt in stmts {
        match stmt {
            Stmt::Let { init, .. } => {
                if let Some(expr) = init {
                    visit(expr);
                }
            }
            Stmt::Expr(expr) | Stmt::Throw(expr) | Stmt::Return(Some(expr), _) => visit(expr),
            Stmt::Return(None, _) | Stmt::Break | Stmt::Continue => {}
            Stmt::LabeledBreak(_) | Stmt::LabeledContinue(_) => {}
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                visit(condition);
                walk_stmts(then_branch, visit);
                if let Some(branch) = else_branch {
                    walk_stmts(branch, visit);
                }
            }
            Stmt::While { condition, body } | Stmt::DoWhile { body, condition } => {
                visit(condition);
                walk_stmts(body, visit);
            }
            Stmt::For {
                init,
                condition,
                update,
                body,
            } => {
                if let Some(init) = init {
                    walk_stmts(std::slice::from_mut(init.as_mut()), visit);
                }
                if let Some(condition) = condition {
                    visit(condition);
                }
                if let Some(update) = update {
                    visit(update);
                }
                walk_stmts(body, visit);
            }
            Stmt::Switch {
                discriminant,
                cases,
                ..
            } => {
                visit(discriminant);
                for case in cases {
                    if let Some(test) = &mut case.test {
                        visit(test);
                    }
                    walk_stmts(&mut case.body, visit);
                }
            }
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                walk_stmts(body, visit);
                if let Some(catch) = catch {
                    walk_stmts(&mut catch.body, visit);
                }
                if let Some(finally) = finally {
                    walk_stmts(finally, visit);
                }
            }
            Stmt::Labeled { body, .. } => walk_stmts(std::slice::from_mut(body.as_mut()), visit),
            Stmt::PreallocateBoxes(_) | Stmt::PreallocateTdzBoxes(_) | Stmt::ReleaseBoxes(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use perry_hir::source_remap::INSTALL_ROOT_MARK;

    fn is_install_call(expr: &Expr, literal: &str) -> bool {
        matches!(expr, Expr::Call { callee, args, .. }
            if matches!(callee.as_ref(), Expr::ExternFuncRef { name, .. } if name == "js_install_path_literal")
            && matches!(args.as_slice(), [Expr::String(s)] if s == literal))
    }

    #[test]
    fn marked_literals_and_keys_go_through_the_install_root() {
        let path = format!("{INSTALL_ROOT_MARK}/app/main.cjs");
        let mut get = Expr::PropertyGet {
            object: Box::new(Expr::LocalGet(1)),
            property: path.clone(),
            byte_offset: 3,
            byte_end: 9,
        };
        resolve_expr(&mut get);
        let Expr::IndexGet {
            index,
            byte_offset: 3,
            ..
        } = &get
        else {
            panic!("a marked key is a computed access: {get:?}");
        };
        assert!(is_install_call(index, &path));

        let mut stmts = vec![
            Stmt::Expr(Expr::String(path.clone())),
            Stmt::Expr(Expr::String("/srv".into())),
        ];
        walk_stmts(&mut stmts, &mut resolve_expr);
        let [Stmt::Expr(first), Stmt::Expr(second)] = stmts.as_slice() else {
            unreachable!()
        };
        assert!(is_install_call(first, &path));
        assert!(matches!(second, Expr::String(s) if s == "/srv"));
    }

    #[test]
    fn unmarked_programs_are_unchanged() {
        let mut get = Expr::PropertyGet {
            object: Box::new(Expr::LocalGet(1)),
            property: "/srv/app/main.cjs".into(),
            byte_offset: 0,
            byte_end: 0,
        };
        resolve_expr(&mut get);
        assert!(matches!(get, Expr::PropertyGet { .. }));
    }
}
