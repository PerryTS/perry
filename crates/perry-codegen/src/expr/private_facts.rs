//! Private fields and private methods through the whole-program facts: which
//! accesses of `recv.#x` need no brand check, no shape compare and no miss.
//!
//! The facts name every class an instance in `recv` can have. The access is
//! proven when each of them is the declaring class or a subclass of it, and
//! the declaring class is a root class whose construction cannot be observed
//! before `#x` exists ([`present_from_the_start`]). Then a receiver that lacks
//! `#x` (another class, a Proxy, a static, an instance before `super()`
//! returns) is not among the values of `recv`. The facts' own `definite` row
//! does not say that much: it leaves out a read that throws because it comes
//! before the field.
//!
//! The slot is the field's place in the declaring class
//! (`perry_hir::private_names::construction_entries`), or the one its class
//! family gives it, and it is inside the object whoever allocated it
//! (`new_alloc::unlisted_inline_width_in`). A `definite` row also means the
//! class is evaluated once, so the storage key is the template's.

use perry_hir::{Class, Expr};

use super::FnCtx;
use super::wpfacts_access::{self, Access, FieldProof, K_NUM};
use crate::codegen::{FactsArrRep, FactsField, FactsRep};

/// The most fields whose room in the object is certain (the cap of
/// `new_alloc::unlisted_field_slot_count_in`).
const MAX_SLOT: usize = 64;

/// The facts' row of private field `key` (its storage key) of class `cid`.
pub(super) fn row<'a>(ctx: &'a FnCtx<'_>, cid: u32, key: &str) -> Option<&'a FactsField> {
    ctx.wpfacts.private_fields.get(&(cid, key.to_string()))
}

/// The receiver, the declaring class id and the source name of an instance
/// private field's guard. An update nests the read's guard in the write's.
fn field_guard(guard: &Expr) -> Option<(&Expr, u32, &str)> {
    let Expr::PrivateGuard {
        class_id,
        field_name,
        kind: 0,
        op: 0 | 1,
        object,
        ..
    } = guard
    else {
        return None;
    };
    match field_guard(object) {
        Some(inner) if inner.1 == *class_id && inner.2 == field_name => Some(inner),
        Some(_) => None,
        None => Some((object, *class_id, field_name)),
    }
}

/// The classes of `receiver` when each is the class `class_id`, declared here
/// as a root class, or a subclass of it, and `receiver` is an object of one of
/// them; with the declaring class and the binding's name.
fn owned_receiver<'c>(
    ctx: &FnCtx<'c>,
    receiver: &Expr,
    class_id: u32,
) -> Option<(Vec<u32>, &'c Class, String)> {
    // A check build keeps the checked access: its witnesses find a field by
    // its public name.
    if class_id == 0
        || ctx.wpfacts_off
        || crate::verify_facts::witnesses()
        || !ctx.scalar_ctor_target.is_empty()
        || wpfacts_access::scalar_receiver(ctx, receiver)
    {
        return None;
    }
    let (recv, binding) = wpfacts_access::receiver(ctx, receiver)?;
    if recv.checked
        || recv.class_ids.is_empty()
        || recv.nullable && !wpfacts_access::tested_in_block(ctx, receiver)
    {
        return None;
    }
    let owner = *ctx
        .classes
        .get(&wpfacts_access::class_name_of(ctx, class_id)?)?;
    if owner.extends.is_some() || owner.extends_name.is_some() || !ordinary(owner) {
        return None;
    }
    recv.class_ids
        .iter()
        .all(|&cid| {
            cid == class_id
                || ctx
                    .wpfacts
                    .class_ancestors
                    .get(&cid)
                    .is_some_and(|chain| chain.last() == Some(&class_id))
        })
        .then_some((recv.class_ids, owner, binding))
}

/// A class of this module whose instances are allocated at the class's own
/// layout.
fn ordinary(class: &Class) -> bool {
    class.extends_expr.is_none()
        && class.native_extends.is_none()
        && !class.heritage_lexically_shadowed
        && !class.is_imported_stub()
        && !class.is_nested
        && class.alloc_width_hint == 0
        && class.specialized_from.is_none()
        && class.decorators.is_empty()
}

/// The place of private field `name` in `class`, when every object code can
/// see as an instance has the field: no initializer up to it hands the
/// half-built object to any code. A closure as the whole value only stores
/// the receiver, and nothing can call it before the later fields exist.
fn present_from_the_start(class: &Class, name: &str) -> Option<usize> {
    let at = class
        .fields
        .iter()
        .position(|f| f.is_private && f.name == name)?;
    let fields = &class.fields[..=at];
    (at < MAX_SLOT
        && fields.iter().enumerate().all(|(i, f)| {
            f.key_expr.is_none()
                && f.origin == perry_hir::ClassFieldOrigin::Definition
                && f.decorators.is_empty()
                && !fields[..i].iter().any(|g| g.name == f.name)
                && f.init.as_ref().is_none_or(|e| {
                    matches!(e, Expr::Closure { .. })
                        || !crate::layout_families::mentions_receiver(e)
                })
        }))
    .then_some(at)
}

/// Does `cid`, a class without a family, put the fields of its root class
/// `root` first in an object with room for them?
fn local_chain_reaches(ctx: &FnCtx<'_>, cid: u32, root: u32) -> bool {
    let Some(mut name) = wpfacts_access::class_name_of(ctx, cid) else {
        return false;
    };
    for _ in 0..32 {
        let Some(class) = ctx.classes.get(&name) else {
            return false;
        };
        if class.id == root {
            return true;
        }
        match &class.extends_name {
            Some(parent) if ordinary(class) => name.clone_from(parent),
            _ => return false,
        }
    }
    false
}

/// The proof of `guard.key`, `key` the storage key of the field `guard`
/// checks. Never nullable, never guarded: the access is the slot.
pub(super) fn prove(
    ctx: &FnCtx<'_>,
    guard: &Expr,
    key: &str,
    access: Access,
) -> Option<FieldProof> {
    let (receiver, class_id, name) = field_guard(guard)?;
    if ctx.wpfacts.private_fields.is_empty()
        || key != perry_hir::private_names::private_value_key(class_id, name)
    {
        return None;
    }
    let (class_ids, owner, binding) = owned_receiver(ctx, receiver, class_id)?;
    let place = present_from_the_start(owner, name)? as u32;
    let mut slot = None;
    let mut lane = false;
    let mut kind_mask = 0;
    let mut reps = Vec::new();
    for &cid in &class_ids {
        let f = row(ctx, cid, key)?;
        let at = match wpfacts_access::family_slot(ctx, cid, key).ok()? {
            Some(at) => at,
            None if f.slot == place && local_chain_reaches(ctx, cid, class_id) => {
                lane = true;
                place
            }
            None => return None,
        };
        if f.kind_mask == 0
            || *slot.get_or_insert(at) != at
            || access != Access::Get && crate::codegen::key_may_be_constfn_at(key, at)
        {
            return None;
        }
        kind_mask |= f.kind_mask;
        reps.push(f.rep);
    }
    let slot = slot?;
    let all = |set: &dyn Fn(&(u32, String)) -> bool| {
        class_ids.iter().all(|&cid| set(&(cid, key.to_string())))
    };
    crate::facts_consumed::used();
    Some(FieldProof {
        class_names: class_ids
            .iter()
            .map(|&cid| {
                wpfacts_access::class_name_of(ctx, cid).unwrap_or_else(|| format!("class#{cid}"))
            })
            .collect(),
        slot,
        slots: vec![slot; class_ids.len()],
        nullable: false,
        kind_mask,
        ta_stable: false,
        ta_kind: None,
        raw_f64: false,
        number: kind_mask == K_NUM,
        any_f64_lane: lane && kind_mask & K_NUM != 0,
        binding,
        checked: false,
        maybe_absent: false,
        array: joined_array(&reps),
        num_rep: None,
        num_zero_ok: false,
        booleans: all(&|at| ctx.wpfacts.boolean_fields.contains(at)),
        nullish_booleans: all(&|at| ctx.wpfacts.nullish_boolean_fields.contains(at)),
        class_ids,
    })
}

fn joined_array(reps: &[FactsRep]) -> Option<FactsArrRep> {
    let mut out: Option<FactsArrRep> = None;
    for rep in reps {
        let FactsRep::Arr(r) = *rep else { return None };
        out = Some(out.map_or(r, |o| FactsArrRep::join(o, r)));
    }
    out
}

/// Can the check `guard` of an instance private field never fail?
pub(super) fn guard_holds(ctx: &FnCtx<'_>, guard: &Expr) -> bool {
    field_guard(guard).is_some_and(|(_, class_id, name)| {
        let key = perry_hir::private_names::private_value_key(class_id, name);
        prove(ctx, guard, &key, Access::Get).is_some()
    })
}

/// Does every value of `receiver` carry the brand of class `class_id`, and is
/// the class evaluated once? Construction adds the brand ahead of the first
/// field initializer, so no code sees an instance without it.
pub(crate) fn brand_holds(ctx: &FnCtx<'_>, receiver: &Expr, class_id: u32) -> bool {
    let Some((class_ids, _, _)) = owned_receiver(ctx, receiver, class_id) else {
        return false;
    };
    // A definite field is a field of a class evaluated once.
    let once = class_ids.iter().all(|&cid| {
        ctx.wpfacts
            .classes
            .get(&cid)
            .is_some_and(|c| c.fields.iter().any(|f| !f.declared && !f.reserved))
            || ctx.classes.values().any(|c| {
                c.id == class_id
                    && c.fields.iter().filter(|f| f.is_private).any(|f| {
                        let key = perry_hir::private_names::private_value_key(class_id, &f.name);
                        row(ctx, cid, &key).is_some()
                    })
            })
    });
    if once {
        crate::facts_consumed::used();
    }
    once
}

#[cfg(test)]
#[path = "private_facts_tests.rs"]
mod tests;
