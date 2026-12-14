//! The copying drain's straight loop over an array's slots (R-SLOT-LOOP).
//!
//! An array reached `scan_object_fields`' generic walk:
//! `visit_gc_rewrite_slots_inline` → the layout descriptor walk → one `Range`
//! descriptor → a visitor closure per element, which asked its parent's
//! weak-holder and remembering facts through lazy `Option`s, visited the slot,
//! and re-read it to feed a `changed` flag for a rewrite hook the Array type
//! does not have. The closure stayed out of line: on gchostile `fragment` it
//! was ~104 of the ~210 instructions each array element cost, with the
//! classification (`mark_addr`) the rest (callgrind, MINORCOST4).
//!
//! This is the same walk for `GC_TYPE_ARRAY`, written out: the same slots in
//! the same order as `visit_gc_rewrite_slot_descriptors_with`'s Array arm —
//! the `named` layout object, the dense element prefix unless the layout
//! state is pointer-free, then the key-attributes word — and each slot handed
//! straight to `visit_slot_with_parent_facts`. The parent facts are decided
//! once per array: weak is `false` by type (`is_weak_holder_header` answers
//! false for every array), remembering is `ParentRemembering::of` (the copy's
//! destination). Nothing is stored.
//!
//! It declines (returns `false` having done nothing) only up front, from the
//! header and the type table: a layout-scan trace (the generic walk counts
//! every slot read for it), a type-table entry that stopped describing
//! `GC_TYPE_ARRAY` as this assumes, or a payload selection other than
//! pointer-free, all-pointers or all.
//!
//! Drift is checked, not trusted: test and debug-assertion builds enumerate
//! every array this path scans with the generic walk too, and the two slot
//! lists must be identical (`assert_matches_generic_walk`). Witness:
//! `gc::tests::copying_array_scan`.

use super::copying_parent_facts::ParentRemembering;
use super::*;

/// The slots the generic walk hands the drain for a plain array, in its
/// order. Iterated, not stored.
#[derive(Clone, Copy)]
struct PlainArrayPlan {
    named: Option<GcMutableSlot>,
    elements: HeapSlotRange,
    key_attrs: Option<GcMutableSlot>,
}

impl PlainArrayPlan {
    #[inline(always)]
    fn is_empty(&self) -> bool {
        self.named.is_none() && self.elements.slot_count() == 0 && self.key_attrs.is_none()
    }
}

/// May this path scan the array at all? From the header and per-thread state
/// alone, before any side effect.
#[inline(always)]
unsafe fn plain_array_admissible(header: *mut GcHeader) -> bool {
    (*header).obj_type == GC_TYPE_ARRAY
        && (*header).gc_flags & GC_FLAG_FORWARDED == 0
        // A layout-scan trace counts every slot read; not reproduced here.
        && !layout_scan_trace_active()
        && matches!(
            gc_type_rewrite_descriptor_kind(GC_TYPE_ARRAY),
            GcRewriteDescriptorKind::Array
        )
        && matches!(
            gc_type_layout_slot_kind(GC_TYPE_ARRAY),
            GcLayoutSlotKind::ArrayElements
        )
        && gc_type_rewrite_hook_kind(GC_TYPE_ARRAY) == GcRewriteHookKind::None
}

/// `gc_child_slots`' ArrayElements arm, the generic layout walk's payload
/// selection, and the Array arm's key-attributes slot, as a plan. Reads only;
/// `None` (a selection this loop does not walk) leaves the generic walk to
/// the caller.
#[inline(always)]
unsafe fn plain_array_plan(header: *mut GcHeader) -> Option<PlainArrayPlan> {
    let arr = (header as *mut u8).add(GC_HEADER_SIZE) as *mut crate::array::ArrayHeader;
    let key_attrs = ((*header)._reserved & crate::gc::GC_ARRAY_KEY_ATTRS != 0)
        .then(|| GcMutableSlot::new(crate::array::key_attrs_slot(arr), None));
    let none = HeapSlotRange::new(std::ptr::null_mut(), 0);
    let Some(range) = crate::array::gc_element_slot_range(arr) else {
        // The generic walk's EMPTY iterator: no named edge, no payload.
        return Some(PlainArrayPlan {
            named: None,
            elements: none,
            key_attrs,
        });
    };
    let named = (!(*arr).named.is_null())
        .then(|| GcMutableSlot::pointer(std::ptr::addr_of_mut!((*arr).named).cast::<usize>()));
    let elements = match heap_payload_slot_selection(header, range) {
        HeapPayloadSlotSelection::Empty | HeapPayloadSlotSelection::PointerFree { .. } => none,
        HeapPayloadSlotSelection::Masked {
            mask: LayoutSlotMask::AllPointers,
            ..
        }
        | HeapPayloadSlotSelection::All { .. } => range,
        HeapPayloadSlotSelection::Masked { .. } => return None,
    };
    #[cfg(test)]
    let elements = sabotage::perturb(elements);
    Some(PlainArrayPlan {
        named,
        elements,
        key_attrs,
    })
}

impl<const PAR: bool> CopyingNurseryCollector<PAR> {
    /// Scan a plain array through its [`PlainArrayPlan`]. `false` means
    /// nothing was done and the caller must take the generic walk.
    #[inline(always)]
    pub(super) unsafe fn scan_plain_array<const DIAGNOSTICS: bool>(
        &mut self,
        header: *mut GcHeader,
    ) -> bool {
        if !plain_array_admissible(header) {
            return false;
        }
        let Some(plan) = plain_array_plan(header) else {
            return false;
        };
        #[cfg(test)]
        sabotage::note_scan();
        #[cfg(test)]
        let cross_check = !sabotage::cross_check_disabled();
        #[cfg(all(not(test), debug_assertions))]
        let cross_check = true;
        #[cfg(any(test, debug_assertions))]
        if cross_check {
            assert_matches_generic_walk(header, &plan);
        }
        if plan.is_empty() {
            return true;
        }
        // Asked lazily by the generic walk at its first slot; both are
        // properties of the header alone.
        debug_assert!(!crate::weakref::is_weak_holder_header(header));
        #[cfg(test)]
        let remembering = if sabotage::forgetting_remembering() {
            ParentRemembering::Never
        } else {
            ParentRemembering::of(header, self.heap.skip_remembering)
        };
        #[cfg(not(test))]
        let remembering = ParentRemembering::of(header, self.heap.skip_remembering);
        if let Some(slot) = plan.named {
            self.visit_slot_with_parent_facts::<DIAGNOSTICS>(slot, header, false, remembering);
        }
        let elements = plan.elements;
        for index in 0..elements.slot_count() {
            self.visit_slot_with_parent_facts::<DIAGNOSTICS>(
                GcMutableSlot::new(elements.slot(index), None),
                header,
                false,
                remembering,
            );
        }
        if let Some(slot) = plan.key_attrs {
            self.visit_slot_with_parent_facts::<DIAGNOSTICS>(slot, header, false, remembering);
        }
        // Admission established that the Array type has no post-rewrite hook:
        // nothing consumes a per-slot before/after comparison.
        true
    }
}

/// The generic walk must enumerate exactly the slots of the plan.
#[cfg(any(test, debug_assertions))]
unsafe fn assert_matches_generic_walk(header: *mut GcHeader, plan: &PlainArrayPlan) {
    let mut generic = Vec::new();
    visit_gc_rewrite_slots::<{ cfg!(test) }>(header, |slot| {
        generic.push((slot.slot as usize, slot.is_parent_owned()));
    });
    let elements =
        (0..plan.elements.slot_count()).map(|i| GcMutableSlot::new(plan.elements.slot(i), None));
    let expected: Vec<_> = plan
        .named
        .into_iter()
        .chain(elements)
        .chain(plan.key_attrs)
        .map(|slot| (slot.slot as usize, slot.is_parent_owned()))
        .collect();
    assert!(
        generic == expected,
        "copying_array_scan: the plain-array plan enumerated different slots than the \
         generic walk for header {header:p}: a traced edge would be lost or invented \
         (generic {} slots, plan {} slots)",
        generic.len(),
        expected.len()
    );
}

/// Test-only sabotage and a liveness counter for the plain-array path.
/// Witness: `gc::tests::copying_array_scan`.
#[cfg(test)]
pub(crate) mod sabotage {
    use std::cell::Cell;

    thread_local! {
        static DROP_LAST_ELEMENT: Cell<bool> = const { Cell::new(false) };
        static FORGET_REMEMBERING: Cell<bool> = const { Cell::new(false) };
        static NO_CROSS_CHECK: Cell<bool> = const { Cell::new(false) };
        static SCANS: Cell<u32> = const { Cell::new(0) };
    }

    pub(super) fn note_scan() {
        SCANS.with(|c| c.set(c.get().wrapping_add(1)));
    }

    /// Arrays this path scanned on this thread.
    pub(crate) fn scans() -> u32 {
        SCANS.with(Cell::get)
    }

    pub(super) fn cross_check_disabled() -> bool {
        NO_CROSS_CHECK.with(Cell::get)
    }

    pub(super) fn forgetting_remembering() -> bool {
        FORGET_REMEMBERING.with(Cell::get)
    }

    /// Forget the last element: the one a bound mistake loses.
    pub(super) fn perturb(elements: super::HeapSlotRange) -> super::HeapSlotRange {
        if DROP_LAST_ELEMENT.with(Cell::get) && elements.slot_count() > 0 {
            return super::HeapSlotRange::new(elements.slots(), elements.slot_count() - 1);
        }
        elements
    }

    macro_rules! guard {
        ($name:ident, $cell:ident) => {
            pub(crate) struct $name(bool);

            impl $name {
                pub(crate) fn arm() -> Self {
                    Self($cell.with(|c| c.replace(true)))
                }
            }

            impl Drop for $name {
                fn drop(&mut self) {
                    $cell.with(|c| c.set(self.0));
                }
            }
        };
    }

    guard!(DropLastElement, DROP_LAST_ELEMENT);
    guard!(ForgetRemembering, FORGET_REMEMBERING);
    guard!(NoCrossCheck, NO_CROSS_CHECK);
}
