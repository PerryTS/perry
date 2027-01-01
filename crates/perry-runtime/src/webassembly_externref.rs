//! JavaScript values that wasm holds as `externref`s.
//!
//! The host keeps an `externref`'s payload out of the collector's sight, so a
//! payload is an index into this table and never the value itself: the root
//! scanner visits the table, which keeps the value alive.
//! Each crossing takes an entry. While no wasm call is active, a collection, or
//! a call once entries have piled up, frees those that no wasm table or global
//! holds.

use std::cell::RefCell;

use super::*;
use crate::value::TAG_NULL;

#[derive(Default)]
struct ExternRefs {
    values: Vec<f64>,
    free: Vec<u32>,
    /// Entries in use after the last release.
    kept: usize,
    /// Table elements and globals that the last release walked.
    places: usize,
    /// Root scans that go by before one releases again.
    skip: usize,
    /// Wasm ran, or JS stored a reference, since the last release.
    touched: bool,
}

crate::perry_thread_local! {
    static EXTERNREFS: RefCell<ExternRefs> = const {
        RefCell::new(ExternRefs {
            values: Vec::new(),
            free: Vec::new(),
            kept: 0,
            places: 0,
            skip: 0,
            touched: false,
        })
    };
}

/// Entries that may pile up before the first release.
const RELEASE_AT: usize = 1024;

/// Places one root scan may walk without letting later ones off.
const PLACES_PER_SCAN: usize = 1 << 16;

/// The payload for `value`; `null` is the host's null payload.
pub(super) fn to_externref(value: f64) -> u64 {
    if value.to_bits() == TAG_NULL {
        return TAG_NULL;
    }
    EXTERNREFS.with(|refs| {
        let refs = &mut *refs.borrow_mut();
        if let Some(index) = refs.free.pop() {
            refs.values[index as usize] = value;
            return u64::from(index);
        }
        refs.values.push(value);
        refs.values.len() as u64 - 1
    })
}

/// The value of a payload from [`to_externref`].
pub(super) fn from_externref(payload: u64) -> f64 {
    if payload == TAG_NULL {
        return f64::from_bits(TAG_NULL);
    }
    EXTERNREFS.with(|refs| {
        let refs = refs.borrow();
        refs.values
            .get(payload as usize)
            .copied()
            .unwrap_or_else(nanbox_undefined)
    })
}

/// Free the entries that no wasm table or global holds, once enough are in
/// use. The caller knows that no wasm call is active: the host cannot see the
/// references in a running function, nor arguments still on their way.
pub(super) fn release_unheld_externrefs() {
    EXTERNREFS.with(|refs| {
        let refs = &mut *refs.borrow_mut();
        // A walk over many places pays off only after as many crossings.
        let due = RELEASE_AT.max(refs.kept).max(refs.places / 4);
        if refs.used() >= refs.kept + due {
            refs.release();
        }
        // After the release: what this crossing drops is for the next one.
        refs.touched = true;
    });
}

/// The same once per collection, however few are in use, so that a value wasm
/// dropped does not wait for later crossings. With many places to walk, only
/// every so many root scans do it (a collection can make several). The caller
/// knows that no call is active.
pub(super) fn release_externrefs_for_collection() {
    EXTERNREFS.with(|refs| {
        let refs = &mut *refs.borrow_mut();
        if !refs.touched || refs.used() == 0 {
            return;
        }
        if refs.skip > 0 {
            refs.skip -= 1;
            return;
        }
        refs.release();
    });
}

unsafe extern "C" fn mark_held(held: *mut c_void, payload: u64) {
    let held = unsafe { &mut *(held as *mut Vec<bool>) };
    if let Some(held) = held.get_mut(payload as usize) {
        *held = true;
    }
}

/// Mark what the host's tables and globals hold; the number of places read.
fn mark_held_by_host(held: &mut Vec<bool>) -> usize {
    // The runtime's unit tests link no host.
    if cfg!(test) {
        return 0;
    }
    unsafe { perry_wasm_host_visit_externrefs(mark_held, (&raw mut *held).cast()) }
}

impl ExternRefs {
    fn used(&self) -> usize {
        self.values.len() - self.free.len()
    }

    fn release(&mut self) {
        let mut held = vec![false; self.values.len()];
        let places = mark_held_by_host(&mut held);
        if places != usize::MAX {
            self.release_except(&held);
            self.places = places;
            self.skip = places / PLACES_PER_SCAN;
        }
        self.kept = self.used();
        self.touched = false;
    }

    fn release_except(&mut self, held: &[bool]) {
        self.free.clear();
        for (index, value) in self.values.iter_mut().enumerate() {
            if !held[index] {
                *value = nanbox_undefined();
                self.free.push(index as u32);
            }
        }
    }
}

pub(super) fn scan_externref_roots(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    EXTERNREFS.with(|refs| {
        for value in &mut refs.borrow_mut().values {
            visitor.visit_nanbox_f64_slot(value);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn released_entries_are_used_again_and_held_ones_stay() {
        let null = f64::from_bits(TAG_NULL);
        assert_eq!(to_externref(null), TAG_NULL);
        assert_eq!(from_externref(TAG_NULL).to_bits(), TAG_NULL);
        let payloads = [10.0, 11.0, 12.0].map(to_externref);
        assert_eq!(payloads.map(from_externref), [10.0, 11.0, 12.0]);

        EXTERNREFS.with(|refs| refs.borrow_mut().release_except(&[false, true, false]));
        assert_eq!(from_externref(payloads[1]), 11.0);
        let mut again = [20.0, 21.0].map(to_externref);
        again.sort_unstable();
        assert_eq!(again, [payloads[0], payloads[2]]);
        assert_eq!(to_externref(22.0), 3);
        assert_eq!(from_externref(payloads[1]), 11.0);
    }

    #[test]
    fn a_crossing_that_released_leaves_its_own_values_to_the_next_collection() {
        for value in 0..RELEASE_AT {
            to_externref(value as f64);
        }
        release_unheld_externrefs();
        EXTERNREFS.with(|refs| {
            let refs = refs.borrow();
            assert_eq!(refs.used(), 0, "it released");
            assert!(refs.touched);
        });
    }

    #[test]
    fn a_payload_names_its_value_after_a_collection() {
        let _nursery = crate::gc::CopyingNurseryTestGuard::new(0);
        let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
        crate::gc::register_runtime_handle_root_scanner_for_tests();
        crate::gc::gc_register_mutable_root_scanner(scan_externref_roots);

        // The table is the array's only root.
        let array = crate::array::js_array_push_f64(crate::array::js_array_alloc(1), 7.0);
        let before = array_value(array);
        let payload = to_externref(before);
        crate::gc::js_gc_collect();
        let after = from_externref(payload);
        let address = |value: f64| JSValue::from_bits(value.to_bits()).as_pointer::<u8>() as usize;
        assert!(
            crate::gc::kept_in_place(address(after), address(before)),
            "the array keeps its cell, and a collection reached it"
        );
        let array = address(after) as *const crate::array::ArrayHeader;
        assert_eq!(crate::array::js_array_get_f64(array, 0), 7.0);
    }
}
