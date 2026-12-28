//! The collector's work on cells that only a program with objects makes.
//!
//! On wasm a program proven to hold only primitives does not link the object
//! part of the runtime (`object_value_doors`). Its heap has strings, growing
//! strings and the console's argument array, so the collector needs neither
//! the walk of every other kind of cell nor their side tables. The calls into
//! those go through the slots here, which [`install`] fills. An empty slot
//! takes a walk of the primitive kinds, and any other kind stops the program:
//! a cell passed over in silence would be a dangling pointer later.

use super::copying::CopyingNurseryCollector;
use super::dead_owner::{CORE_DEAD_KEY_PRUNES, DEAD_KEY_PRUNES, DeadKeyPrune};
use super::static_scan::StaticScan;
use super::*;
use crate::feature_hooks::Hook;
use crate::weakref::FullWeakProcessingState;

type SlotDescriptors = unsafe fn(*mut GcHeader, &mut dyn FnMut(GcMutableSlotDescriptor));
type WeakStep = fn(&mut FullWeakProcessingState, &ValidPointerSet, bool, bool, usize) -> bool;

static SLOT_DESCRIPTORS: Hook<SlotDescriptors> = Hook::empty();
static COPY_SCAN: Hook<unsafe fn(&mut CopyingNurseryCollector, *mut GcHeader)> = Hook::empty();
static STATIC_SCAN: Hook<unsafe fn(*mut GcHeader, Option<bool>) -> Option<StaticScan>> =
    Hook::empty();
static DEAD_KEYS: Hook<fn() -> &'static [DeadKeyPrune]> = Hook::empty();
static WEAK_TARGETS: Hook<fn(&CopyingPointerSet, bool)> = Hook::empty();
static WEAK_STEP: Hook<WeakStep> = Hook::empty();
static REWRITE_HOOK: Hook<fn(u8, usize)> = Hook::empty();
static MOVE_HOOK: Hook<fn(u8, usize, usize)> = Hook::empty();
static FINALIZE_HOOK: Hook<unsafe fn(u8, *mut u8)> = Hook::empty();

// The walks of the realm image's cells, which only a program with objects
// stores into.
pub(super) static IMAGE_PREFLIGHT: Hook<unsafe fn(&mut CopyingNurseryPreflight)> = Hook::empty();
pub(super) static IMAGE_COPY: Hook<unsafe fn(&mut CopyingNurseryCollector) -> usize> =
    Hook::empty();
pub(super) static IMAGE_MARK: Hook<fn(&ValidPointerSet, bool) -> usize> = Hook::empty();
pub(super) static IMAGE_REWRITE: Hook<fn(&ValidPointerSet)> = Hook::empty();
pub(super) static IMAGE_RECONSTRUCT: Hook<fn() -> usize> = Hook::empty();

/// Fill every slot. Start-up calls it before the program makes a value.
pub(crate) fn install() {
    runtime_root_table::install_object_scanners();
    SLOT_DESCRIPTORS.set(layout_slot_visit::visit_every_kind);
    COPY_SCAN.set(CopyingNurseryCollector::scan_object_fields::<false>);
    STATIC_SCAN.set(static_scan::static_scan);
    DEAD_KEYS.set(|| DEAD_KEY_PRUNES);
    WEAK_TARGETS.set(crate::weakref::process_weak_targets_from_registry);
    WEAK_STEP.set(FullWeakProcessingState::step);
    REWRITE_HOOK.set(types::rewrite_hook_body);
    MOVE_HOOK.set(types::move_hook_body);
    FINALIZE_HOOK.set(types::finalize_hook_body);
    IMAGE_PREFLIGHT.set(image_cells::preflight_image_roots);
    IMAGE_COPY.set(image_cells::visit_image_roots_copying::<false>);
    IMAGE_MARK.set(image_cells::mark_image_roots);
    IMAGE_REWRITE.set(image_cells::rewrite_image_roots);
    IMAGE_RECONSTRUCT.set(image_cells::reconstruct_image_remembered_set);
}

#[cold]
#[inline(never)]
fn unexpected_cell(obj_type: u8) -> ! {
    panic!("perry: cell kind {obj_type:#x} in a program linked without objects")
}

pub(super) unsafe fn visit_slot_descriptors(
    header: *mut GcHeader,
    visit: &mut dyn FnMut(GcMutableSlotDescriptor),
) {
    match SLOT_DESCRIPTORS.get() {
        Some(every_kind) => every_kind(header, visit),
        None => visit_primitive_kinds(header, visit),
    }
}

/// The slots of a cell a primitive program can hold. Every element word of an
/// array is offered: the visitors skip the words that are not references.
unsafe fn visit_primitive_kinds(
    header: *mut GcHeader,
    visit: &mut dyn FnMut(GcMutableSlotDescriptor),
) {
    if header.is_null() || (*header).gc_flags & GC_FLAG_FORWARDED != 0 {
        return;
    }
    let user = (header as *mut u8).add(GC_HEADER_SIZE);
    match gc_type_rewrite_descriptor_kind((*header).obj_type) {
        GcRewriteDescriptorKind::Leaf => {}
        GcRewriteDescriptorKind::GrowingString => {
            visit(GcMutableSlotDescriptor::Slot(GcMutableSlot::pointer(
                crate::string::growing::buffer_slot(user),
            )));
        }
        GcRewriteDescriptorKind::Array => {
            let array = user.cast::<crate::array::ArrayHeader>();
            if !(*array).named.is_null() || (*header)._reserved & GC_ARRAY_KEY_ATTRS != 0 {
                unexpected_cell((*header).obj_type);
            }
            if let Some(range) = crate::array::gc_element_slot_range(array) {
                visit(GcMutableSlotDescriptor::Range {
                    range,
                    layout_kind: None,
                });
            }
        }
        _ => unexpected_cell((*header).obj_type),
    }
}

pub(super) unsafe fn copy_scan(collector: &mut CopyingNurseryCollector, header: *mut GcHeader) {
    match COPY_SCAN.get() {
        Some(every_kind) => every_kind(collector, header),
        None => visit_primitive_kinds(header, &mut |descriptor| {
            descriptor.visit_slots(&mut |slot| {
                let remembering = copying_parent_facts::ParentRemembering::of(
                    header,
                    collector.heap.skip_remembering,
                );
                collector.visit_slot_with_parent_facts::<false>(slot, header, false, remembering);
            });
        }),
    }
}

pub(super) unsafe fn static_scan_of(header: *mut GcHeader, full: bool) -> Option<StaticScan> {
    STATIC_SCAN.get()?(header, Some(full))
}

pub(super) fn dead_key_prunes() -> &'static [DeadKeyPrune] {
    match DEAD_KEYS.get() {
        Some(every_table) => every_table(),
        None => &CORE_DEAD_KEY_PRUNES,
    }
}

/// No weak holder exists without objects, so there is nothing to decide.
pub(super) fn process_weak_targets(ptrs: &CopyingPointerSet, enqueue_callbacks: bool) {
    if let Some(process) = WEAK_TARGETS.get() {
        process(ptrs, enqueue_callbacks);
    }
}

pub(super) fn step_weak(
    state: &mut FullWeakProcessingState,
    valid_ptrs: &ValidPointerSet,
    minor_only: bool,
    budget: usize,
) -> bool {
    WEAK_STEP
        .get()
        .is_none_or(|step| step(state, valid_ptrs, minor_only, true, budget))
}

pub(super) fn run_rewrite_hook(obj_type: u8, user: usize) {
    match REWRITE_HOOK.get() {
        Some(run) => run(obj_type, user),
        None => unexpected_cell(obj_type),
    }
}

pub(super) fn run_move_hook(obj_type: u8, old_user: usize, new_user: usize) {
    match MOVE_HOOK.get() {
        Some(run) => run(obj_type, old_user, new_user),
        None => unexpected_cell(obj_type),
    }
}

pub(super) unsafe fn run_finalize_hook(obj_type: u8, user: *mut u8) {
    match FINALIZE_HOOK.get() {
        Some(run) => run(obj_type, user),
        None => unexpected_cell(obj_type),
    }
}
