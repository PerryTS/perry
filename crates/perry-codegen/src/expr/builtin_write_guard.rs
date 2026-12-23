//! The built-in-member write guard's sites (owner 2026-12-22, lane
//! STATICWRITE; `perry-runtime` `builtin_write_guard.rs`).
//!
//! A store, definition or delete whose key the compiler does not know may not
//! replace a built-in static or global function. The run-time-key store
//! entries (`js_put_value_set_dynamic`, `js_dyn_index_set*`) ask that
//! themselves; the sites here call an entry a known key also uses, so they ask
//! first, with `js_builtin_write_check`.

use super::FnCtx;
use crate::types::DOUBLE;
use perry_hir::Expr;

/// Can `key` name a member without the compiler knowing which? A constant is
/// a name the builtin-write scan read (`perry_transform::static_write_keys`
/// keeps the ones it did not read no constant, and marks a choice of names it
/// did read).
fn unread_key(ctx: &FnCtx<'_>, key: &Expr) -> bool {
    !matches!(
        key,
        Expr::Number(_)
            | Expr::Integer(_)
            | Expr::WellKnownSymbol(_)
            | Expr::SymbolFor(_)
            | Expr::WtfString(_)
    ) && !perry_hir::builtin_write_flag::is_named_key(key)
        && super::proxy_reflect::static_string_write_key(ctx, key).is_none()
        && !crate::type_analysis::is_numeric_expr(ctx, key)
        && !perry_hir::builtin_write_flag::allowed()
}

/// Ask before the write of `target[key_value]`, `key`'s value. `value`: what
/// is stored (`None`: a definition or a delete).
pub(crate) fn check(
    ctx: &mut FnCtx<'_>,
    key: &Expr,
    target: &str,
    key_value: &str,
    value: Option<&str>,
) {
    if !unread_key(ctx, key) {
        return;
    }
    let undefined = crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
    ctx.block().call_void(
        "js_builtin_write_check",
        &[
            (DOUBLE, target),
            (DOUBLE, key_value),
            (DOUBLE, value.unwrap_or(&undefined)),
        ],
    );
}

/// The `Object.assign` entry for `source`: an object literal's keys are names
/// the scan read.
pub(crate) fn assign_entry(ctx: &FnCtx<'_>, source: &Expr) -> &'static str {
    let literal = match source {
        Expr::Object(_) => true,
        Expr::New { class_name, .. } => ctx
            .classes
            .get(class_name)
            .is_some_and(|c| c.is_literal_shape()),
        _ => false,
    };
    if literal && !perry_hir::builtin_write_flag::allowed() {
        "js_object_assign_one_named"
    } else {
        "js_object_assign_one"
    }
}
