//! Which HIR nodes write a local: the one rule every "does this code write
//! local x" scan asks of each statement and expression it visits.
//!
//! A scan that matched only `LocalSet` and `Update` missed the declarations:
//! a `var` declarator is a `Stmt::Let` of the function's one binding
//! (ECMA-262 14.3.2.1: it is a PutValue of that binding), so
//! `var a = [..8]; for (...; i < a.length; ...) { var a = [1, 2]; }` writes
//! `a` in the loop although no expression assigns it.

use crate::ir::{Expr, Stmt};
use crate::types::LocalId;

/// Whether `stmt` itself (not a statement or expression nested in it)
/// writes local `id`: a `Let` of `id` (a `var` declarator stores into the
/// function's one binding; a `let`/`const` declarator gives its binding a
/// new value), or a `try` whose `catch` clause binds `id` to the thrown
/// value.
pub fn stmt_writes_local_itself(stmt: &Stmt, id: LocalId) -> bool {
    match stmt {
        Stmt::Let { id: l, .. } => *l == id,
        Stmt::Try { catch: Some(c), .. } => c.param.as_ref().is_some_and(|(l, _)| *l == id),
        _ => false,
    }
}

/// Whether `expr` itself (not an expression nested in it) writes local
/// `id`: an assignment or an update of it.
pub fn expr_writes_local_itself(expr: &Expr, id: LocalId) -> bool {
    matches!(expr, Expr::LocalSet(l, _) | Expr::Update { id: l, .. } if *l == id)
}

static UNDEFINED: Expr = Expr::Undefined;

/// The value a `Stmt::Let` stores: its initializer, or `undefined` (a
/// `let x;` stores `undefined`; a `var x;` redeclaration stores nothing,
/// which reading it as `undefined` covers conservatively).
pub fn let_stored_value(init: &Option<Expr>) -> &Expr {
    init.as_ref().unwrap_or(&UNDEFINED)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Type;

    fn let_of(id: LocalId, init: Option<Expr>) -> Stmt {
        Stmt::Let {
            id,
            name: "a".into(),
            ty: Type::Any,
            mutable: true,
            init,
            byte_offset: 0,
            lexical: false,
        }
    }

    #[test]
    fn a_declaration_writes_its_local_as_an_assignment_does() {
        assert!(stmt_writes_local_itself(
            &let_of(3, Some(Expr::Integer(1))),
            3
        ));
        assert!(stmt_writes_local_itself(&let_of(3, None), 3));
        assert!(!stmt_writes_local_itself(&let_of(4, None), 3));
        assert!(expr_writes_local_itself(
            &Expr::LocalSet(3, Box::new(Expr::Integer(1))),
            3
        ));
        assert!(!expr_writes_local_itself(&Expr::LocalGet(3), 3));
        assert!(matches!(let_stored_value(&None), Expr::Undefined));
    }
}
