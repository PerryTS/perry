//! Private, object-owned facts share an ordinary GC array. Slots are private
//! runtime state, never public own properties or an owner-address registry.
use crate::array::ArrayHeader;

pub(crate) const ASYNC_RESOURCE: u32 = 4;
pub(crate) const WASM_INSTANCE: u32 = 5;
pub(crate) const WASI_CONTEXT: u32 = 6;
pub(crate) const COMPONENT_CONTEXT: u32 = 7;
pub(crate) const COMPONENT_IMPORTS: u32 = 8;
pub(crate) const COMPONENT_RESOURCE_OWNER: u32 = 9;
pub(crate) const COMPONENT_RESOURCE_TOKEN: u32 = 10;
pub(crate) const COMPONENT_RESOURCE_STATE: u32 = 11;
pub(crate) const COMPONENT_EXPORTS: u32 = 12;
pub(crate) const COMPONENT_GUEST: u32 = 13;
pub(crate) const COMPONENT_GUEST_RESOURCES: u32 = 14;
pub(crate) const COMPONENT_GUEST_NEXT_RESOURCE: u32 = 15;
pub(crate) const COMPONENT_GUEST_RESOURCE: u32 = 16;
pub(crate) const COMPONENT_HOST_RESOURCES: u32 = 17;
pub(crate) const COMPONENT_HOST_NEXT_RESOURCE: u32 = 18;
pub(crate) const COMPONENT_HOST_RESOURCE: u32 = 19;
pub(crate) const COMPONENT_FINALIZATION: u32 = 20;
pub(crate) const COMPONENT_RESOURCE_PARENT: u32 = 21;
pub(crate) const COMPONENT_ASYNC_IMPORTS: u32 = 22;
pub(crate) const COMPONENT_RESOURCE_BORROW: u32 = 23;
pub(crate) const COMPONENT_ASYNC_RESULT_TYPE: u32 = 24;
pub(crate) const COMPONENT_DRIVER_OWNER: u32 = 25;
pub(crate) const COMPONENT_ASYNC_VALUE: u32 = 26;
pub(crate) const COMPONENT_ASYNC_WRITER: u32 = 27;
pub(crate) const WASM_TABLE: u32 = 28;
/// An Intl service instance's internal-slot record (`intl/slot_record.rs`).
pub(crate) const INTL_SLOTS: u32 = 29;
/// A marked prototype's ChainDesc node (`layout_probe/chain_glue.rs`): the
/// malloc address as a plain number word, so the tracer skips it.
pub(crate) const CHAIN_NODE: u32 = 30;
/// The `ArrayBuffer` a `WebAssembly.Memory` last published ([[BufferObject]]).
pub(crate) const WASM_MEMORY_BUFFER: u32 = 33;
#[cfg(feature = "native-host-wasm")]
pub(crate) const NATIVE_WASM_WRAPPER: u32 = 31;
#[cfg(feature = "native-host-wasm")]
pub(crate) const NATIVE_WASM_BUFFER_OWNER: u32 = 32;

/// Words from a bag to its element zero. A bag is exact: this function is the
/// only place that allocates or regrows one; the allocation records exactly
/// `ArrayHeader` plus `capacity` words (8-aligned, no padding), a bag is never
/// shifted and never carries named properties (no front offset), and every GC
/// copy reallocates the recorded size and copies it verbatim. So its elements
/// start right after its header, and a slot read needs no header-derived base.
pub(crate) const ELEMENTS_WORDS: usize = std::mem::size_of::<ArrayHeader>() / 8;
const _: () = assert!(std::mem::size_of::<ArrayHeader>().is_multiple_of(8));

/// The word of `slot` in `bag`, at a fixed offset. The caller has checked
/// `slot < (*bag).length`.
#[inline(always)]
pub(crate) unsafe fn slot_word(bag: *mut ArrayHeader, slot: u32) -> *mut u64 {
    (bag as *mut u64).add(ELEMENTS_WORDS + slot as usize)
}

pub(crate) unsafe fn bag(owner: usize, create: bool, last_slot: u32) -> *mut ArrayHeader {
    let _publication = crate::gc::GcSuppressScope::new();
    let _edit = if create {
        super::descriptor_state::HolderEdit::new(owner)
    } else {
        None
    };
    let meta = super::descriptor_state::owner_key_target(owner)
        .meta(super::MetaReason::OwnedState, create);
    if meta.is_null() {
        return std::ptr::null_mut();
    }
    let mut bag = (*meta).owned_state as *mut ArrayHeader;
    if create && (bag.is_null() || (*bag).length <= last_slot) {
        let new = crate::array::js_array_alloc_with_length(last_slot + 1);
        debug_assert_eq!(
            crate::array::array_elements_ptr(new),
            slot_word(new, 0),
            "a bag's elements start right after its header"
        );
        if !bag.is_null() {
            for i in 0..(*bag).length {
                crate::array::js_array_set(new, i, crate::array::js_array_get(bag, i));
            }
        }
        crate::gc::runtime_store_gc_heap_word_slot(
            meta as usize,
            std::ptr::addr_of_mut!((*meta).owned_state) as usize,
            new as u64,
        );
        bag = new;
    }
    bag
}

pub(crate) unsafe fn load(owner: usize, slot: u32) -> f64 {
    let bag = bag(owner, false, slot);
    if bag.is_null() {
        f64::from_bits(crate::value::TAG_UNDEFINED)
    } else {
        crate::array::js_array_get_f64(bag, slot)
    }
}

pub(crate) unsafe fn store(owner: usize, slot: u32, value: f64) {
    let _publication = crate::gc::GcSuppressScope::new();
    let bag = bag(owner, true, slot);
    assert!(
        !bag.is_null(),
        "private state requires an owning property holder"
    );
    crate::array::js_array_set_f64(bag, slot, value);
}
