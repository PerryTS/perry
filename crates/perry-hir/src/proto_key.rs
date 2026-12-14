//! DECISIONS 217 (owner 2026-12-13, lane OPT2): which [[Set]] writes may
//! store under `"__proto__"` without `--allow-computed-proto-writes`.
//!
//! This is the ONE definition both sides use: the whole-program facts
//! (`perry-wpfacts`, `StoreSite::proto_checked`) and codegen
//! (`perry-codegen` `expr/proto_key_guard.rs`, `Reflect.set` lowering). They
//! read the same HIR: facts run after the last HIR pass (`hir_finish`), so a
//! key the compiler folded to the constant (`o["__proto__"]`,
//! `"__pro" + "to__"`, a `const k = "__proto__"` read the lowering or
//! `module_const_fold` replaced by its literal: a module const anywhere, a
//! block, loop or function const at a key read its declaration has already
//! run before, including from a closure created after it) is `Expr::String`
//! for both.
//!
//! - A *literal* key is the compile-time constant string `"__proto__"` in the
//!   HIR codegen consumes: the write runs the `__proto__` setter as in Node.
//! - Every other key of a [[Set]] node listed in [`checked_set_key`] is
//!   assumed never to be `"__proto__"`; the compiled program checks it and
//!   stops before such a write.

use crate::ir::Expr;

/// The property name the rule is about.
pub const PROTO: &str = "__proto__";

/// Is the key expression `key` the literal `"__proto__"` (a compile-time
/// constant string equal to it)?
pub fn is_literal_proto_key(key: &Expr) -> bool {
    matches!(key, Expr::String(s) if s == PROTO)
}

/// The key of a [[Set]] node whose key is an expression: `o[k] = v`
/// (`IndexSet`, `PutValueSet`), `o[k]++` (`IndexUpdate`), `super[k] = v` in an
/// object-literal method (`ObjectSuperPropertySet`), `Reflect.set(o, k, v)`
/// (`ReflectSet`).
pub fn set_key(e: &Expr) -> Option<&Expr> {
    match e {
        Expr::IndexSet { index, .. } | Expr::IndexUpdate { index, .. } => Some(index),
        Expr::PutValueSet { key, .. }
        | Expr::ObjectSuperPropertySet { key, .. }
        | Expr::ReflectSet { key, .. } => Some(key),
        _ => None,
    }
}

/// The key of `e` when `e` is a [[Set]] whose key is checked at run time:
/// a [`set_key`] node whose key is not the literal.
pub fn checked_set_key(e: &Expr) -> Option<&Expr> {
    set_key(e).filter(|k| !is_literal_proto_key(k))
}
