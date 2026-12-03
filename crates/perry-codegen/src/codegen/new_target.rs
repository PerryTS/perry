//! `new.target` as a compiled body reads it.
//!
//! The runtime cell (`js_new_target_get`) holds the innermost construction's
//! target for every call made inside it, so only a standalone class
//! constructor, which nothing can `[[Call]]`, reads the cell for its own
//! binding. Every other body that reads `new.target` binds it once at entry
//! ([`bind_own`]); an inlined `new` pushes its own target above that.

use crate::expr::FnCtx;
use crate::nanbox::{double_literal, TAG_UNDEFINED};
use crate::types::{DOUBLE, PTR};

/// The innermost `new.target` binding in scope.
pub(crate) fn current(ctx: &mut FnCtx<'_>) -> String {
    match ctx.new_target_stack.last().cloned() {
        Some(slot) => ctx.block().load(DOUBLE, &slot),
        None => ctx.block().call(DOUBLE, "js_new_target_get", &[]),
    }
}

/// Bind the body's own `new.target` before its first statement runs. A body
/// that can be constructed passes `published`, the body its function objects
/// name, whose info identifies the activation `js_new_target_own` answers for;
/// any other body (a method, an accessor) is never constructed and binds
/// `undefined`.
pub(crate) fn bind_own(ctx: &mut FnCtx<'_>, published: Option<&str>) {
    let undefined = double_literal(f64::from_bits(TAG_UNDEFINED));
    let slot = ctx.func.alloca_entry(DOUBLE);
    let value = match published {
        Some(body) => {
            let info = ctx.block().fn_info_ref(body);
            ctx.func.entry_allocas_push_store(DOUBLE, &undefined, &slot);
            crate::expr::root_entry_alloca(ctx, &slot);
            ctx.block()
                .call(DOUBLE, "js_new_target_own", &[(PTR, &info)])
        }
        None => undefined,
    };
    ctx.block().store(DOUBLE, &value, &slot);
    ctx.new_target_stack.push(slot);
}
