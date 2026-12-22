//! The members of a Map or a Set, which match in any order.

use super::{is_null, is_object, is_undefined, read_both, Mode, Walk};
use crate::gc::{RuntimeHandle, RuntimeHandleScope};
use crate::map::MapHeader;
use crate::object::map_set_subclass::{subclass_backing_of, CollectionBacking};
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
        CollectionBacking::Map(map) => crate::map::js_map_entry_key_at(map, i),
        CollectionBacking::Set(set) => crate::set::js_set_value_at(set, i),
    }
}

fn has(value: &RuntimeHandle<'_>, key: f64) -> bool {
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
    fn keys_equal(self, a: &RuntimeHandle<'_>, i: u32, key: &RuntimeHandle<'_>) -> bool {
        self.values(key_at(a, i), key.get_nanbox_f64())
    }

    /// Node's `setEquiv`.
    pub(super) fn set_members(self, a: &RuntimeHandle<'_>, b: &RuntimeHandle<'_>) -> bool {
        let loose = self.mode == Mode::Loose;
        let scope = RuntimeHandleScope::new();
        // The members of `b` that `a` does not hold by identity.
        let mut pending = Vec::new();
        for i in 0..size(b) {
            let key = key_at(b, i);
            if has(a, key) {
                continue;
            }
            let key = scope.root_nanbox_f64(key);
            if !is_object(key.get_nanbox_f64()) {
                let possible = loose
                    && loose_match(key.get_nanbox_f64())
                        .unwrap_or_else(|other| !has(b, other) && has(a, other));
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
                || size(a),
                |i| !has(b, key_at(a, i)),
                |i, key| self.keys_equal(a, i, key),
            );
        }
        pair_all(
            &mut pending,
            || size(a),
            |i| {
                let key = key_at(a, i);
                if has(b, key) {
                    Step::Done
                } else if loose || is_object(key) {
                    Step::Pair
                } else {
                    Step::Fail
                }
            },
            |i, key| self.keys_equal(a, i, key),
        )
    }

    /// Node's `mapEquiv`.
    pub(super) fn map_entries(self, a: &RuntimeHandle<'_>, b: &RuntimeHandle<'_>) -> bool {
        let loose = self.mode == Mode::Loose;
        let scope = RuntimeHandleScope::new();
        let values_equal = |left: f64, right: f64| {
            let scope = RuntimeHandleScope::new();
            let right = scope.root_nanbox_f64(right);
            let left = lookup(a, left);
            read_both(
                &scope.root_nanbox_f64(left),
                &scope.root_nanbox_f64(lookup(b, right.get_nanbox_f64())),
                RuntimeHandle::get_nanbox_f64,
                |left, right| self.values(left, right),
            )
        };
        // The keys of `b` that `a` does not hold by identity.
        let mut pending = Vec::new();
        for i in 0..size(b) {
            let key = scope.root_nanbox_f64(key_at(b, i));
            let bits = || key.get_nanbox_f64();
            if !is_object(bits()) {
                if has(a, bits()) && values_equal(bits(), bits()) {
                    continue;
                }
                let possible = loose
                    && loose_match(bits()).unwrap_or_else(|other| {
                        has(a, other) && !has(b, other) && values_equal(other, bits())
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
        let entries_equal = |i: u32, key: &RuntimeHandle<'_>| {
            self.keys_equal(a, i, key) && values_equal(key_at(a, i), key.get_nanbox_f64())
        };
        if self.mode == Mode::Partial {
            return pair_some(
                &mut pending,
                || size(a),
                |i| is_object(key_at(a, i)),
                entries_equal,
            );
        }
        pair_all(
            &mut pending,
            || size(a),
            |i| {
                let key = key_at(a, i);
                if is_object(key) {
                    Step::Pair
                } else if has(b, key) {
                    if !loose || values_equal(key, key_at(a, i)) {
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

/// Take the first of `pending` that equals member `i` of the other side.
/// Equal collections mostly share their order, so the search starts at the
/// front.
fn take<'s>(
    pending: &mut Vec<RuntimeHandle<'s>>,
    i: u32,
    equal: &impl Fn(u32, &RuntimeHandle<'s>) -> bool,
) -> bool {
    let found = pending.iter().position(|key| equal(i, key));
    if let Some(at) = found {
        pending.remove(at);
    }
    found.is_some()
}

/// Whether each member of `a` that needs it pairs with its own of `pending`.
fn pair_all<'s>(
    pending: &mut Vec<RuntimeHandle<'s>>,
    len: impl Fn() -> u32,
    step: impl Fn(u32) -> Step,
    equal: impl Fn(u32, &RuntimeHandle<'s>) -> bool,
) -> bool {
    (0..len()).all(|i| match step(i) {
        Step::Done => true,
        Step::Fail => false,
        Step::Pair => take(pending, i, &equal),
    })
}

/// Whether every one of `pending` pairs with its own member of `a`.
fn pair_some<'s>(
    pending: &mut Vec<RuntimeHandle<'s>>,
    len: impl Fn() -> u32,
    counts: impl Fn(u32) -> bool,
    equal: impl Fn(u32, &RuntimeHandle<'s>) -> bool,
) -> bool {
    let len = len();
    (0..len).any(|i| {
        if counts(i) {
            take(pending, i, &equal);
        }
        pending.is_empty()
    })
}
