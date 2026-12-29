//! The members of a Map or a Set, which match in any order.

use super::{Mode, Walk, is_null, is_object, is_undefined};
use crate::gc::{RuntimeHandle, RuntimeHandleScope};
use crate::map::MapHeader;
use crate::object::map_set_subclass::{CollectionBacking, subclass_backing_of};
use crate::set::SetHeader;

/// The collection of `value`: its own cell, or the one a Map or Set subclass
/// instance is backed by.
fn backing(value: &RuntimeHandle<'_>) -> CollectionBacking {
    let value = value.get_nanbox_f64();
    subclass_backing_of(value).unwrap_or_else(|| {
        let addr = super::address(value);
        if crate::map::is_registered_map(addr) {
            CollectionBacking::Map(addr as *mut MapHeader)
        } else {
            CollectionBacking::Set(addr as *mut SetHeader)
        }
    })
}

pub(super) fn size(value: &RuntimeHandle<'_>) -> u32 {
    match backing(value) {
        CollectionBacking::Map(map) => crate::map::js_map_size(map),
        CollectionBacking::Set(set) => crate::set::js_set_size(set),
    }
}

/// The member of a Set, or the key of a Map.
fn key_at(value: &RuntimeHandle<'_>, i: u32) -> f64 {
    match backing(value) {
        CollectionBacking::Map(map) => crate::collection_hook_slots::js_map_entry_key_at(map, i),
        CollectionBacking::Set(set) => crate::collection_hook_slots::js_set_value_at(set, i),
    }
}

/// A member as it was when its turn came: comparing its key can run a getter
/// that replaces it.
struct Member<'s> {
    key: RuntimeHandle<'s>,
    /// `undefined` in a Set.
    value: RuntimeHandle<'s>,
}

fn member_at<'s>(scope: &'s RuntimeHandleScope, of: &RuntimeHandle<'_>, i: u32) -> Member<'s> {
    Member {
        key: scope.root_nanbox_f64(key_at(of, i)),
        value: scope.root_nanbox_f64(match backing(of) {
            CollectionBacking::Map(map) => crate::map::js_map_entry_value_at(map, i),
            CollectionBacking::Set(_) => f64::from_bits(crate::value::TAG_UNDEFINED),
        }),
    }
}

fn holds_key(value: &RuntimeHandle<'_>, key: f64) -> bool {
    match backing(value) {
        CollectionBacking::Map(map) => crate::map::js_map_has(map, key) != 0,
        CollectionBacking::Set(set) => crate::set::js_set_has(set, key) != 0,
    }
}

/// `value.get(key)`; `undefined` for a Set.
fn lookup(value: &RuntimeHandle<'_>, key: f64) -> f64 {
    match backing(value) {
        CollectionBacking::Map(map) => crate::map::js_map_get(map, key),
        CollectionBacking::Set(_) => f64::from_bits(crate::value::TAG_UNDEFINED),
    }
}

/// Node's `findLooseMatchingPrimitives`: whether another primitive can be
/// `==` to `key` (`Some`), or the one value that can (`None`).
fn loose_match(key: f64) -> Result<bool, f64> {
    if is_undefined(key) {
        return Err(f64::from_bits(crate::value::TAG_NULL));
    }
    if is_null(key) {
        return Err(f64::from_bits(crate::value::TAG_UNDEFINED));
    }
    // SAFETY: reads the brand of any value.
    if unsafe { crate::symbol::js_is_symbol(key) } != 0 {
        return Ok(false);
    }
    let value = crate::value::JSValue::from_bits(key.to_bits());
    Ok(if value.is_any_string() {
        !crate::builtins::js_number_coerce(key).is_nan()
    } else {
        !value.is_number() || !key.is_nan()
    })
}

/// What a member of `a` needs before it is paired with one of `b`.
enum Step {
    Done,
    Fail,
    Pair,
}

impl Walk<'_> {
    fn keys_equal(self, member: &Member<'_>, key: &RuntimeHandle<'_>) -> bool {
        self.equal_values(member.key.get_nanbox_f64(), key.get_nanbox_f64())
    }

    /// Node's `setEquiv`.
    pub(super) fn set_members(self, a: &RuntimeHandle<'_>, b: &RuntimeHandle<'_>) -> bool {
        let loose = self.mode == Mode::Loose;
        let scope = RuntimeHandleScope::new();
        // The members of `b` that `a` does not hold by identity.
        let mut pending = crate::gc::RootedSlice::new();
        for i in 0..size(b) {
            let key = key_at(b, i);
            if holds_key(a, key) {
                continue;
            }
            let key = scope.root_nanbox_f64(key);
            if !is_object(key.get_nanbox_f64()) {
                let possible = loose
                    && loose_match(key.get_nanbox_f64())
                        .unwrap_or_else(|other| !holds_key(b, other) && holds_key(a, other));
                if !possible {
                    return false;
                }
            }
            pending.push(key);
        }
        if pending.is_empty() {
            return true;
        }
        if self.mode == Mode::Partial {
            return pair_some(
                &mut pending,
                a,
                |member| !holds_key(b, member.key.get_nanbox_f64()),
                |member, key| self.keys_equal(member, key),
            );
        }
        pair_all(
            &mut pending,
            a,
            |member| {
                let key = member.key.get_nanbox_f64();
                if holds_key(b, key) {
                    Step::Done
                } else if loose || is_object(key) {
                    Step::Pair
                } else {
                    Step::Fail
                }
            },
            |member, key| self.keys_equal(member, key),
        )
    }

    /// Node's `mapEquiv`.
    pub(super) fn map_entries(self, a: &RuntimeHandle<'_>, b: &RuntimeHandle<'_>) -> bool {
        let loose = self.mode == Mode::Loose;
        let scope = RuntimeHandleScope::new();
        let value_equals = |left: f64, key: f64| {
            let scope = RuntimeHandleScope::new();
            let left = scope.root_nanbox_f64(left);
            let right = lookup(b, key);
            self.equal_values(left.get_nanbox_f64(), right)
        };
        // The keys of `b` that `a` does not hold by identity.
        let mut pending = crate::gc::RootedSlice::new();
        for i in 0..size(b) {
            let key = scope.root_nanbox_f64(key_at(b, i));
            let bits = || key.get_nanbox_f64();
            if !is_object(bits()) {
                if holds_key(a, bits()) && value_equals(lookup(a, bits()), bits()) {
                    continue;
                }
                let possible = loose
                    && loose_match(bits()).unwrap_or_else(|other| {
                        holds_key(a, other)
                            && !holds_key(b, other)
                            && value_equals(lookup(a, other), bits())
                    });
                if !possible {
                    return false;
                }
            }
            pending.push(key);
        }
        if pending.is_empty() {
            return true;
        }
        let entries_equal = |member: &Member<'_>, key: &RuntimeHandle<'_>| {
            self.keys_equal(member, key)
                && value_equals(member.value.get_nanbox_f64(), key.get_nanbox_f64())
        };
        if self.mode == Mode::Partial {
            return pair_some(
                &mut pending,
                a,
                |member| is_object(member.key.get_nanbox_f64()),
                entries_equal,
            );
        }
        pair_all(
            &mut pending,
            a,
            |member| {
                let key = member.key.get_nanbox_f64();
                if is_object(key) {
                    Step::Pair
                } else if holds_key(b, key) {
                    if !loose
                        || value_equals(member.value.get_nanbox_f64(), member.key.get_nanbox_f64())
                    {
                        Step::Done
                    } else {
                        Step::Pair
                    }
                } else if loose {
                    Step::Pair
                } else {
                    Step::Fail
                }
            },
            entries_equal,
        )
    }
}

/// Take the first of `pending` that equals `member` of the other side. Equal
/// collections mostly share their order, so the search starts at the front.
fn take<'s>(
    pending: &mut crate::gc::RootedSlice<'s>,
    member: &Member<'_>,
    equal: &impl Fn(&Member<'_>, &RuntimeHandle<'s>) -> bool,
) -> bool {
    let found = pending.iter().position(|key| equal(member, key));
    if let Some(at) = found {
        let _ = pending.remove(at);
    }
    found.is_some()
}

/// Whether each member of `a` that needs it pairs with its own of `pending`.
fn pair_all<'s>(
    pending: &mut crate::gc::RootedSlice<'s>,
    a: &RuntimeHandle<'_>,
    step: impl Fn(&Member<'_>) -> Step,
    equal: impl Fn(&Member<'_>, &RuntimeHandle<'s>) -> bool,
) -> bool {
    (0..size(a)).all(|i| {
        let scope = RuntimeHandleScope::new();
        let member = member_at(&scope, a, i);
        match step(&member) {
            Step::Done => true,
            Step::Fail => false,
            Step::Pair => take(pending, &member, &equal),
        }
    })
}

/// Whether every one of `pending` pairs with its own member of `a`.
fn pair_some<'s>(
    pending: &mut crate::gc::RootedSlice<'s>,
    a: &RuntimeHandle<'_>,
    counts: impl Fn(&Member<'_>) -> bool,
    equal: impl Fn(&Member<'_>, &RuntimeHandle<'s>) -> bool,
) -> bool {
    (0..size(a)).any(|i| {
        let scope = RuntimeHandleScope::new();
        let member = member_at(&scope, a, i);
        if counts(&member) {
            take(pending, &member, &equal);
        }
        pending.is_empty()
    })
}
