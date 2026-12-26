//! The head of a grown array, back into the field the push read it from.

use anyhow::Result;
use perry_hir::types::Type as HirType;
use perry_hir::Expr;

use crate::expr::{lower_expr, FnCtx};
use crate::rooting;
use crate::types::DOUBLE;

/// The object of the private field a native push appends to, when only
/// running it gives it: an element, a call's result, a getter's. Reading it
/// again for the write-back would run it again.
fn computed_owner<'e>(ctx: &FnCtx<'_>, push: &'e Expr) -> Option<&'e Expr> {
    let Expr::NativeMethodCall {
        object: Some(array),
        ..
    } = push
    else {
        return None;
    };
    let Expr::PropertyGet { object: guard, .. } = array.as_ref() else {
        return None;
    };
    let Expr::PrivateGuard { object: owner, .. } = guard.as_ref() else {
        return None;
    };
    perry_hir::folded_call::native_array_push(push)?;
    (!field_owner_rereads(owner) || owner_runs_getter(ctx, owner)).then_some(owner)
}

/// Is a link of the chain `object` a getter, by its private name or by the
/// type its object is declared to have? An object of no known class is asked
/// by the name alone. A getter not found here only costs the write-back: its
/// link reads as `undefined`.
fn owner_runs_getter(ctx: &FnCtx<'_>, object: &Expr) -> bool {
    match object {
        Expr::PrivateGuard { object, kind, .. } => *kind != 0 || owner_runs_getter(ctx, object),
        Expr::PropertyGet {
            object, property, ..
        } => {
            let named = match crate::type_analysis::receiver_class_name(ctx, object) {
                Some(class) => class_has_getter(ctx, &class, property),
                None => {
                    let ty = crate::type_analysis::static_type_of(ctx, object);
                    type_has_getter(ctx, ty.as_ref().unwrap_or(&HirType::Any), property)
                }
            };
            named || owner_runs_getter(ctx, object)
        }
        _ => false,
    }
}

fn type_has_getter(ctx: &FnCtx<'_>, ty: &HirType, property: &str) -> bool {
    match ty {
        HirType::Named(class) | HirType::Generic { base: class, .. }
            if ctx.classes.contains_key(class) =>
        {
            class_has_getter(ctx, class, property)
        }
        HirType::Union(members) => members.iter().any(|ty| type_has_getter(ctx, ty, property)),
        HirType::Null | HirType::Void => false,
        _ => ctx
            .classes
            .values()
            .any(|class| class.getters.iter().any(|(name, _)| name == property)),
    }
}

fn class_has_getter(ctx: &FnCtx<'_>, class: &str, property: &str) -> bool {
    let mut next = ctx.classes.get(class);
    for _ in 0..64 {
        let Some(class) = next else { return false };
        if class.getters.iter().any(|(name, _)| name == property) {
            return true;
        }
        next = class
            .extends_name
            .as_deref()
            .and_then(|parent| ctx.classes.get(parent));
    }
    false
}

/// A native push to a private field of a [`computed_owner`]: the owner runs
/// once, here, and is held in a root the read of the field and the write-back
/// both take it from. `None` for every other expression, and for the push
/// itself once its owner is held.
pub(crate) fn try_lower_with_owner(ctx: &mut FnCtx<'_>, push: &Expr) -> Result<Option<String>> {
    let Some(owner) = computed_owner(ctx, push) else {
        return Ok(None);
    };
    let key = owner as *const Expr as usize;
    if rooting::receiver_is_materialized(key) {
        return Ok(None);
    }
    let value = lower_expr(ctx, owner)?;
    rooting::with_materialized_receiver(ctx, key, &value, |ctx| lower_expr(ctx, push)).map(Some)
}

/// Is `object`, the object of a pushed field, one [`lower_field_owner`] can
/// read a second time without running program code?
fn field_owner_rereads(object: &Expr) -> bool {
    match object {
        Expr::This | Expr::LocalGet(_) => true,
        Expr::PrivateGuard { object, .. } | Expr::PropertyGet { object, .. } => {
            field_owner_rereads(object)
        }
        _ => false,
    }
}

/// The object of a pushed field, read again after the push: each link as an
/// own data property, `undefined` where a link is anything else. The guard of
/// a private name is not asked again, a link without the field reads as
/// `undefined`.
fn lower_field_owner(ctx: &mut FnCtx<'_>, object: &Expr) -> Result<String> {
    match object {
        Expr::PrivateGuard { object, .. } => lower_field_owner(ctx, object),
        Expr::PropertyGet {
            object, property, ..
        } => {
            let holder = lower_field_owner(ctx, object)?;
            let key = lower_field_key(ctx, property);
            Ok(ctx.block().call(
                DOUBLE,
                "js_own_data_or_undefined",
                &[(DOUBLE, &holder), (DOUBLE, &key)],
            ))
        }
        _ => lower_expr(ctx, object),
    }
}

/// Is `object` the guard of an owner [`try_lower_with_owner`] holds?
fn held_owner(object: &Expr) -> Option<&Expr> {
    let Expr::PrivateGuard { object: owner, .. } = object else {
        return None;
    };
    rooting::receiver_is_materialized(owner.as_ref() as *const Expr as usize).then_some(owner)
}

/// Does [`lower_field_owner`] read a link, rather than only `this` or a local?
fn field_owner_has_link(object: &Expr) -> bool {
    match object {
        Expr::PropertyGet { .. } => true,
        Expr::PrivateGuard { object, .. } => field_owner_has_link(object),
        _ => false,
    }
}

/// The interned key string of `property`, as a value.
fn lower_field_key(ctx: &mut FnCtx<'_>, property: &str) -> String {
    let key_idx = ctx.strings.intern(property);
    let global = format!("@{}", ctx.strings.entry(key_idx).handle_global);
    ctx.block().load(DOUBLE, &global)
}

/// `new_box`, the head a growing push returned, back into `object.property`,
/// where the array was read. The store is no assignment of the program's: it
/// runs no accessor, cannot be rejected, and leaves a field that no longer
/// holds this array (`js_array_field_head_store`). Without it the field
/// reaches the array through the old head.
pub(super) fn write_field_head(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    property: &str,
    new_box: &str,
) -> Result<()> {
    let held = held_owner(object);
    if held.is_none() && !field_owner_rereads(object) {
        return Ok(());
    }
    // The pushed array is held across the reads of a longer chain: a private
    // link may allocate in `js_own_data_or_undefined`.
    let mut group = rooting::open_rooted_group(1);
    let root = group.adopt_emitted(
        ctx,
        rooting::Repr::Boxed,
        new_box,
        held.is_none() && field_owner_has_link(object),
    );
    let holder = match held {
        // The read of its root.
        Some(owner) => lower_expr(ctx, owner)?,
        None => lower_field_owner(ctx, object)?,
    };
    let new_box = group.reread_emitted(ctx, root);
    let key = lower_field_key(ctx, property);
    ctx.block().call_void(
        "js_array_field_head_store",
        &[(DOUBLE, &holder), (DOUBLE, &key), (DOUBLE, &new_box)],
    );
    group.release(ctx);
    Ok(())
}
