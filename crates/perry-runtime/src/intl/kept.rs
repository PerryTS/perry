//! What the slots of a formatter come to, kept per thread.
//!
//! The slots of a service instance never change once its constructor is done,
//! so its number ([`KEY_KEPT`]) names their values for good. A thread that has
//! not seen the number, or has given its place to another formatter, reads the
//! slots again.

use super::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

/// Formatters with places in a [`Table`].
const PLACES: usize = 64;

/// The number goes through an `f64` slot, exact up to 2^53.
static NEXT_KEPT: AtomicU64 = AtomicU64::new(1);

/// Give the finished instance behind `slots` its number.
pub(super) fn number(slots: &crate::gc::RuntimeHandle<'_>) {
    let number = NEXT_KEPT.fetch_add(1, Ordering::Relaxed);
    set_internal_field_from_raw_handle(slots, KEY_KEPT, number as f64);
}

pub(super) struct Table<T>(RefCell<Vec<(u64, Rc<T>)>>);

impl<T> Table<T> {
    pub(super) const fn new() -> Self {
        Self(RefCell::new(Vec::new()))
    }

    /// The value of `obj`, from `load` the first time.
    pub(super) fn of(
        &self,
        obj: *const ObjectHeader,
        load: impl FnOnce(&crate::gc::RuntimeHandle<'_>) -> T,
    ) -> Rc<T> {
        let number = get_slot(obj, KEY_KEPT);
        let number = if number.is_undefined() {
            0
        } else {
            number.to_number() as u64
        };
        self.numbered(number, || {
            let scope = crate::gc::RuntimeHandleScope::new();
            load(&scope.root_raw_const_ptr(obj))
        })
    }

    /// Number 0 is an instance under construction: nothing of it is kept.
    fn numbered(&self, number: u64, load: impl FnOnce() -> T) -> Rc<T> {
        let place = number as usize % PLACES;
        if number != 0
            && let Some((held, kept)) = self.0.borrow().get(place)
            && *held == number
        {
            return kept.clone();
        }
        let kept = Rc::new(load());
        if number != 0 {
            let mut places = self.0.borrow_mut();
            while places.len() <= place {
                places.push((0, kept.clone()));
            }
            places[place] = (number, kept.clone());
        }
        kept
    }
}

/// What a service makes of a language tag alone, for the methods that build
/// a formatter in each call. Only a string runs no code of the program when
/// it is read, so no other `locales` value is looked up here.
pub(super) struct ByTag<T>(RefCell<Vec<(&'static str, String, T)>>);

impl<T: Clone> ByTag<T> {
    /// Tags kept at a time.
    const MOST: usize = 16;

    pub(super) const fn new() -> Self {
        Self(RefCell::new(Vec::new()))
    }

    /// The value of `tag` for the service `kind`, from `find` the first time.
    /// `find` does not return for a malformed tag.
    pub(super) fn of(&self, kind: &'static str, tag: &str, find: impl FnOnce() -> T) -> T {
        if let Some((.., kept)) = self
            .0
            .borrow()
            .iter()
            .find(|(k, t, _)| *k == kind && t == tag)
        {
            return kept.clone();
        }
        let found = find();
        let mut all = self.0.borrow_mut();
        if all.len() >= Self::MOST {
            all.remove(0);
        }
        all.push((kind, tag.to_string(), found.clone()));
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_holds_the_last_formatter_that_took_it() {
        let table = Table::new();
        let loads = std::cell::Cell::new(0);
        let get = |number: u64| {
            *table.numbered(number, || {
                loads.set(loads.get() + 1);
                number
            })
        };
        assert_eq!((get(3), get(3), loads.get()), (3, 3, 1));
        let other = 3 + PLACES as u64;
        assert_eq!((get(other), get(3), loads.get()), (other, 3, 3));
        assert_eq!((get(1), get(2), loads.get()), (1, 2, 5));
        assert_eq!((get(0), get(0), loads.get()), (0, 0, 7));
    }

    #[test]
    fn a_tag_is_resolved_once_for_each_service() {
        let kept = ByTag::new();
        let finds = std::cell::Cell::new(0);
        let get = |kind, tag: &str| {
            kept.of(kind, tag, || {
                finds.set(finds.get() + 1);
                format!("{kind} {tag}")
            })
        };
        assert_eq!(get(KIND_NUMBER, "es"), get(KIND_NUMBER, "es"));
        assert_eq!(finds.get(), 1);
        assert_ne!(get(KIND_COLLATOR, "es"), get(KIND_NUMBER, "es"));
        assert_eq!(finds.get(), 2);
        for n in 0..40 {
            get(KIND_NUMBER, &n.to_string());
        }
        assert_eq!(kept.0.borrow().len(), ByTag::<String>::MOST);
    }
}
