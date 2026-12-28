//! The parts of an iterator record that a pattern's lowering recognizes. The
//! HIR (`perry_hir` `iterator_record`, `destructuring`) emits them.

use perry_hir::{CompareOp, Expr, Stmt};

/// The arguments of `e`, if it calls the record function `name`.
pub(super) fn runtime<'a>(e: &'a Expr, name: &str) -> Option<&'a [Expr]> {
    match e {
        Expr::NativeMethodCall {
            module,
            class_name: None,
            object: None,
            method,
            args,
            ..
        } if module == "__perry_runtime" && method == name => Some(args),
        _ => None,
    }
}

pub(super) fn let_init(s: &Stmt) -> Option<(u32, &Expr)> {
    match s {
        Stmt::Let {
            id, init: Some(e), ..
        } => Some((*id, e)),
        _ => None,
    }
}

/// `local == true`.
pub(super) fn is_set(e: &Expr, local: u32) -> bool {
    matches!(e, Expr::Compare { op: CompareOp::Eq, left, right, .. }
        if matches!(left.as_ref(), Expr::LocalGet(id) if *id == local)
            && matches!(right.as_ref(), Expr::Bool(true)))
}

/// Whether `body`, from the `catch` of a pattern in `mode`, does nothing but
/// close the iterator and throw `error` again.
fn only_closes(body: &[Stmt], mode: u32, error: u32) -> bool {
    body.iter().all(|stmt| match stmt {
        Stmt::Throw(Expr::LocalGet(id)) => *id == error,
        Stmt::Expr(Expr::Conditional {
            condition,
            else_expr,
            ..
        }) => is_set(condition, mode) && runtime(else_expr, "arrayRecordClose").is_some(),
        Stmt::If {
            then_branch,
            else_branch,
            ..
        } => {
            only_closes(then_branch, mode, error)
                && else_branch
                    .as_ref()
                    .is_none_or(|otherwise| only_closes(otherwise, mode, error))
        }
        _ => false,
    })
}

/// Whether every path through `body` ends in throwing `error`. The transform
/// that inlines a `finally` (`perry_transform` `finally_inline`) puts the
/// `catch` in an `if`, with a throw at the end of both branches.
fn rethrows(body: &[Stmt], error: u32) -> bool {
    match body.last() {
        Some(Stmt::Throw(Expr::LocalGet(id))) => *id == error,
        Some(Stmt::If {
            then_branch,
            else_branch: Some(otherwise),
            ..
        }) => rethrows(then_branch, error) && rethrows(otherwise, error),
        _ => false,
    }
}

/// The body of `stmt`, if it is the `try` that closes the iterator of a
/// pattern in `mode` and does nothing else. With no iterator to close, a
/// `catch` that always throws its error again is the same as no `catch`.
pub(super) fn guarded_body(stmt: &Stmt, mode: u32) -> Option<&[Stmt]> {
    let Stmt::Try {
        body,
        catch: Some(catch),
        finally: None,
        forof_completion: None,
        ..
    } = stmt
    else {
        return None;
    };
    let (error, _) = catch.param.as_ref()?;
    (rethrows(&catch.body, *error) && only_closes(&catch.body, mode, *error))
        .then_some(body.as_slice())
}
