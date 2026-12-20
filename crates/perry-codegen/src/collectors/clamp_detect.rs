//! Clamp-pattern / integer-return detectors. All gates exclude
//! `was_plain_async` alongside `is_async`/`is_generator`: the
//! async-to-generator pre-pass rewrites a plain-async body into a state
//! machine whose returns no longer mean what the pattern matchers assume.

use super::i32_locals::integer_literal_fits_i32;
use perry_hir::{BinaryOp, Expr, Function, Stmt, UnaryOp};

pub fn detect_clamp3(f: &Function) -> Option<(u32, u32, u32)> {
    if f.is_async || f.is_generator || f.was_plain_async || f.params.len() != 3 {
        return None;
    }
    if !matches!(f.return_type, perry_hir::types::Type::Number) {
        return None;
    }
    if f.body.len() != 3 {
        return None;
    }
    let (v_id, lo_id, hi_id) = (f.params[0].id, f.params[1].id, f.params[2].id);
    // [0] If { cond: Compare(Lt, v, lo), then: [Return(lo)] }
    if let Stmt::If {
        condition:
            Expr::Compare {
                op: perry_hir::CompareOp::Lt,
                left,
                right,
                ..
            },
        then_branch,
        else_branch: None,
    } = &f.body[0]
    {
        if !matches!(left.as_ref(), Expr::LocalGet(id) if *id == v_id) {
            return None;
        }
        if !matches!(right.as_ref(), Expr::LocalGet(id) if *id == lo_id) {
            return None;
        }
        if then_branch.len() != 1 {
            return None;
        }
        if !matches!(&then_branch[0], Stmt::Return(Some(Expr::LocalGet(id)), _) if *id == lo_id) {
            return None;
        }
    } else {
        return None;
    }
    // [1] If { cond: Compare(Gt, v, hi), then: [Return(hi)] }
    if let Stmt::If {
        condition:
            Expr::Compare {
                op: perry_hir::CompareOp::Gt,
                left,
                right,
                ..
            },
        then_branch,
        else_branch: None,
    } = &f.body[1]
    {
        if !matches!(left.as_ref(), Expr::LocalGet(id) if *id == v_id) {
            return None;
        }
        if !matches!(right.as_ref(), Expr::LocalGet(id) if *id == hi_id) {
            return None;
        }
        if then_branch.len() != 1 {
            return None;
        }
        if !matches!(&then_branch[0], Stmt::Return(Some(Expr::LocalGet(id)), _) if *id == hi_id) {
            return None;
        }
    } else {
        return None;
    }
    // [2] Return(v)
    if !matches!(&f.body[2], Stmt::Return(Some(Expr::LocalGet(id)), _) if *id == v_id) {
        return None;
    }
    Some((v_id, lo_id, hi_id))
}

/// Detect a 1-param clampU8 pattern: `if (v < 0) return 0; if (v > 255) return 255; return v|0;`
///
/// The third statement must actually coerce (`v | 0`, another bitwise op, or
/// an integer literal). A body ending in bare `return v;` passes a fractional
/// in-range `v` through unchanged, so treating its callers' results as
/// int-producing (clamp_u8_functions feeds `clamp_fn_ids` as an
/// argument-INdependent admission in `collect_integer_locals`) would put a
/// truncating i32 shadow slot on a non-integer value.
pub fn detect_clamp_u8(f: &Function) -> bool {
    if f.is_async || f.is_generator || f.was_plain_async || f.params.len() != 1 {
        return false;
    }
    if f.body.len() != 3 {
        return false;
    }
    let v_id = f.params[0].id;
    if let Stmt::If {
        condition:
            Expr::Compare {
                op: perry_hir::CompareOp::Lt,
                left,
                right,
                ..
            },
        then_branch,
        else_branch: None,
    } = &f.body[0]
    {
        if !matches!(left.as_ref(), Expr::LocalGet(id) if *id == v_id) {
            return false;
        }
        if !matches!(right.as_ref(), Expr::Integer(0)) {
            return false;
        }
        if !matches!(
            then_branch.as_slice(),
            [Stmt::Return(Some(Expr::Integer(0)), _)]
        ) {
            return false;
        }
    } else {
        return false;
    }
    if let Stmt::If {
        condition:
            Expr::Compare {
                op: perry_hir::CompareOp::Gt,
                left,
                right,
                ..
            },
        then_branch,
        else_branch: None,
    } = &f.body[1]
    {
        if !matches!(left.as_ref(), Expr::LocalGet(id) if *id == v_id) {
            return false;
        }
        if !matches!(right.as_ref(), Expr::Integer(255)) {
            return false;
        }
        if !matches!(
            then_branch.as_slice(),
            [Stmt::Return(Some(Expr::Integer(255)), _)]
        ) {
            return false;
        }
    } else {
        return false;
    }
    // [2] Return of an int-coercing expression (`v | 0`, bitwise, Integer).
    matches!(&f.body[2], Stmt::Return(Some(e), _) if returns_int_expr(e))
}

// No whole-function i64 specialization admission rule lives here: one would admit `number`
// parameters as integers without proof and bound no intermediate, and neither is statically
// provable for self-recursive bodies (#7238).

/// Detect functions that always return an integer value (all return paths
/// end with `| 0`, `>>> 0`, or another bitwise op). These functions can be
/// treated as int-producing at call sites, enabling the i32 fast path for
/// `h = userImul(h, p)` style patterns.
pub fn returns_integer(f: &Function) -> bool {
    if f.is_async || f.is_generator || f.was_plain_async {
        return false;
    }
    if !matches!(f.return_type, perry_hir::types::Type::Number) {
        return false;
    }
    never_falls_off_end(&f.body) && returns_int_stmts(&f.body)
}

/// Falling off the end yields `undefined`, which an i32 slot reads as 0. Only
/// a last `return`, `throw`, or `if` whose branches both end in one is proof;
/// any other ending keeps the f64 path.
fn never_falls_off_end(ss: &[Stmt]) -> bool {
    match ss.last() {
        Some(Stmt::Return(..) | Stmt::Throw(_)) => true,
        Some(Stmt::If {
            then_branch,
            else_branch: Some(else_branch),
            ..
        }) => never_falls_off_end(then_branch) && never_falls_off_end(else_branch),
        _ => false,
    }
}

pub fn returns_i32_identity_arg(f: &Function) -> bool {
    if f.is_async || f.is_generator || f.was_plain_async || f.params.len() != 1 {
        return false;
    }
    if !matches!(f.return_type, perry_hir::types::Type::Number) {
        return false;
    }
    let param_id = f.params[0].id;
    matches!(
        f.body.as_slice(),
        [Stmt::Return(Some(expr), _)] if returns_i32_identity_expr(expr, param_id)
    )
}

fn returns_i32_identity_expr(expr: &Expr, param_id: u32) -> bool {
    match expr {
        Expr::LocalGet(id) => *id == param_id,
        Expr::Binary {
            op: BinaryOp::BitOr,
            left,
            right,
            ..
        } if matches!(right.as_ref(), Expr::Integer(0)) => {
            returns_i32_identity_expr(left, param_id)
        }
        _ => false,
    }
}

/// Every `return` of the function, at any statement depth, returns an
/// integer. A return inside a loop, `try`, `switch` or labeled statement is a
/// return of the function too: admitting from the top-level returns alone lets
/// a caller store `return 0.25` from a loop in an i32 slot (#16811). The match
/// names every variant so a new statement kind must say whether it holds one.
pub fn returns_int_stmts(ss: &[Stmt]) -> bool {
    ss.iter().all(returns_int_stmt)
}

fn returns_int_stmt(s: &Stmt) -> bool {
    match s {
        Stmt::Return(Some(e), _) => returns_int_expr(e),
        // `return;` yields `undefined`, never an integer.
        Stmt::Return(None, _) => false,
        Stmt::If {
            then_branch,
            else_branch,
            ..
        } => {
            returns_int_stmts(then_branch) && else_branch.as_deref().map_or(true, returns_int_stmts)
        }
        Stmt::While { body, .. } | Stmt::DoWhile { body, .. } => returns_int_stmts(body),
        Stmt::For { init, body, .. } => {
            init.as_deref().map_or(true, returns_int_stmt) && returns_int_stmts(body)
        }
        Stmt::Labeled { body, .. } => returns_int_stmt(body),
        Stmt::Try {
            body,
            catch,
            finally,
            ..
        } => {
            returns_int_stmts(body)
                && catch.as_ref().map_or(true, |c| returns_int_stmts(&c.body))
                && finally.as_deref().map_or(true, returns_int_stmts)
        }
        Stmt::Switch { cases, .. } => cases.iter().all(|c| returns_int_stmts(&c.body)),
        // No nested statements, so no return of this function.
        Stmt::Let { .. }
        | Stmt::Expr(_)
        | Stmt::Break
        | Stmt::Continue
        | Stmt::LabeledBreak(_)
        | Stmt::LabeledContinue(_)
        | Stmt::Throw(_)
        | Stmt::PreallocateBoxes(_)
        | Stmt::PreallocateTdzBoxes(_)
        | Stmt::ReleaseBoxes(_) => true,
    }
}
/// `e` cannot evaluate to a BigInt or an object, by its form alone. A binary
/// operator with one such operand yields no BigInt: the other operand being a
/// BigInt throws (ECMA-262 13.15.3), except under `+` beside a String, where
/// the result is a String.
fn never_bigint(e: &Expr) -> bool {
    match e {
        Expr::Integer(_)
        | Expr::Number(_)
        | Expr::Bool(_)
        | Expr::String(_)
        | Expr::Null
        | Expr::Undefined
        | Expr::NumberCoerce(_)
        | Expr::MathImul(..)
        | Expr::Compare { .. } => true,
        Expr::Unary { op, operand } => {
            matches!(op, UnaryOp::Pos | UnaryOp::Not) || never_bigint(operand)
        }
        Expr::Binary {
            op: BinaryOp::UShr, ..
        } => true,
        Expr::Binary { left, right, .. } => never_bigint(left) || never_bigint(right),
        Expr::Conditional {
            then_expr,
            else_expr,
            ..
        } => never_bigint(then_expr) && never_bigint(else_expr),
        _ => false,
    }
}

pub fn returns_int_expr(e: &Expr) -> bool {
    match e {
        Expr::Integer(n) => integer_literal_fits_i32(*n),
        // `>>> 0` produces u32, not a signed i32 — caller paths that
        // feed this through an i32 slot (`integer_locals` propagation,
        // i32-init fast path on Lets) sign-extend the high bit and
        // print the negative form via `toString(16)`. Exclude UShr
        // here so functions ending in `return h >>> 0` (FNV-1a hashes,
        // CRC, etc.) stay outside `returns_int_functions` and force
        // their callers onto the f64 result path.
        //
        // Other bitwise ops (BitAnd / BitOr / BitXor / Shl / Shr) all
        // produce SIGNED i32 per JS spec — safe to round-trip through
        // an i32 slot.
        //
        // Over two BigInts they produce a BigInt, whatever the declared types
        // say: one operand must be no BigInt by construction.
        Expr::Binary {
            op:
                BinaryOp::BitAnd | BinaryOp::BitOr | BinaryOp::BitXor | BinaryOp::Shl | BinaryOp::Shr,
            left,
            right,
            ..
        } => never_bigint(left) || never_bigint(right),
        Expr::MathImul(_, _) => true,
        // `c ? 1 : -1`: one of two integers. `PERRY_UNBOXED_CLASS_FIELDS=0`
        // keeps the selection out.
        Expr::Conditional {
            then_expr,
            else_expr,
            ..
        } if !crate::stmt::this_field_fast_off() => {
            returns_int_expr(then_expr) && returns_int_expr(else_expr)
        }
        _ => false,
    }
}
