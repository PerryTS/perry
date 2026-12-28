//! Keep module bindings global while giving its TLA body the async function CPS path.
use perry_hir::{Expr, Function, Module, Stmt, types::Type};

pub fn lower_async_module_body(module: &mut Module) {
    if !module.has_top_level_await || module.async_init_function.is_some() {
        return;
    }
    let id = crate::generator::compute_max_func_id(module) + 1;
    // A function binding initialized at link time stays a declaration: the
    // body never assigns it (16.2.1.7.3.1 InitializeEnvironment).
    let linked = module.link_time_function_bindings();
    let mut body = std::mem::take(&mut module.init);
    body.retain(|stmt| {
        let seed = matches!(
            stmt,
            Stmt::Let { id, init: Some(Expr::FuncRef(func)), .. } if linked.contains(&(*id, *func))
        );
        if seed {
            module.init.push(stmt.clone());
        }
        !seed
    });
    lift_bindings(&mut body, &mut module.init);
    module.functions.push(Function {
        byte_offset: module.byte_offset,
        id,
        name: format!("__async_module_body_{id}"),
        type_params: Vec::new(),
        params: Vec::new(),
        return_type: Type::Any,
        body,
        is_async: true,
        is_generator: false,
        is_strict: module.init_is_strict,
        is_exported: false,
        captures: Vec::new(),
        decorators: Vec::new(),
        was_plain_async: false,
        was_unrolled: false,
        construct_only: false,
    });
    module.async_init_function = Some(id);
}

// Destructuring introduces Try/IteratorClose scaffolding around module
// declarations. Loop/block locals retain their generator activation scope.
fn lift_bindings(body: &mut Vec<Stmt>, declarations: &mut Vec<Stmt>) {
    body.retain_mut(|stmt| {
        if let Stmt::Try {
            body,
            catch,
            finally,
            ..
        } = stmt
        {
            lift_bindings(body, declarations);
            if let Some(catch) = catch {
                lift_bindings(&mut catch.body, declarations);
            }
            if let Some(finally) = finally {
                lift_bindings(finally, declarations);
            }
            return true;
        }
        if let Stmt::Let {
            id,
            name,
            ty,
            mutable,
            init,
            ..
        } = stmt
        {
            declarations.push(Stmt::Let {
                lexical: false,
                byte_offset: 0, /*HPOS*/
                id: *id,
                name: name.clone(),
                ty: ty.clone(),
                mutable: *mutable,
                init: None,
            });
            // Without an initializer the declaration stores nothing when it is
            // evaluated: `var y;` returns empty (14.3.2.1), so the binding keeps
            // its value. A `let y;` does store `undefined` (14.3.1.2), and
            // lowering gives it that initializer.
            let Some(value) = init.take() else {
                return false;
            };
            *stmt = Stmt::Expr(Expr::LocalSet(*id, Box::new(value)));
        }
        true
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn declare(id: u32, init: Option<Expr>) -> Stmt {
        Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id,
            name: format!("b{id}"),
            ty: Type::Any,
            mutable: true,
            init,
        }
    }

    /// `var y;` stores nothing when it is evaluated (ECMA-262 14.3.2.1);
    /// `let y;` stores `undefined` (14.3.1.2), which lowering spells out.
    #[test]
    fn only_a_declaration_with_an_initializer_stores() {
        let mut body = vec![
            declare(1, Some(Expr::Integer(7))),
            Stmt::Try {
                byte_offset: 0,
                forof_completion: None,
                body: vec![declare(1, None)],
                catch: None,
                finally: Some(vec![declare(2, Some(Expr::Undefined))]),
            },
            declare(1, None),
        ];
        let mut declarations = Vec::new();
        lift_bindings(&mut body, &mut declarations);
        assert_eq!(declarations.len(), 4);
        assert!(
            declarations
                .iter()
                .all(|d| matches!(d, Stmt::Let { init: None, .. }))
        );
        let [
            Stmt::Expr(Expr::LocalSet(1, seven)),
            Stmt::Try { body, finally, .. },
        ] = &body[..]
        else {
            panic!("{body:?}");
        };
        assert!(matches!(**seven, Expr::Integer(7)));
        assert!(body.is_empty(), "{body:?}");
        let Some([Stmt::Expr(Expr::LocalSet(2, value))]) = finally.as_deref() else {
            panic!("{finally:?}");
        };
        assert!(matches!(**value, Expr::Undefined));
    }
}
