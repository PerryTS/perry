//! The shared byte cell, its single traced link and ordinary property bag.

/// Opaque shared header for every byte-family owner and view.
/// Field access belongs to store; emitted access uses perry-abi constants.
// The byte store starts at offset 16 on every target (BYTES_STORE), and
// typed-array elements may require 8-byte alignment. Round the ILP32 header
// up from 12 bytes as well, preserving the native layout and link offset.
#[repr(C, align(8))]
pub struct BufferHeader {
    /// Length in bytes
    length: u32,
    /// Capacity (allocated space)
    capacity: u32,
    /// Owner or ordinary shaped property bag; the cell's only traced edge.
    link: usize,
}

pub(crate) mod layout;

use crate::object::ObjectHeader;
use crate::value::JSValue;

/// The first byte of an engine-owned bag key, which is no UTF-8. A property
/// name reaches a bag as `&str`, never as raw bytes, so the two sets of keys
/// have no key in common. `get_property_attrs_bytes`, which takes bytes,
/// answers `None` for this byte on a byte cell.
pub(crate) const ENGINE_KEY_LEAD: u8 = 0xff;
pub(crate) const ARRAY_BUFFER_KEY: &[u8] = b"\xffarray-buffer";
pub(crate) const VIEW_OWNER_KEY: &[u8] = b"\xffview-owner";
pub(crate) const PIN_OVERFLOW_KEY: &[u8] = b"\xffpin-overflow";
pub(crate) const PROTOTYPE_KEY: &[u8] = b"\xffprototype";
const _: () = assert!(
    ARRAY_BUFFER_KEY[0] == ENGINE_KEY_LEAD
        && VIEW_OWNER_KEY[0] == ENGINE_KEY_LEAD
        && PIN_OVERFLOW_KEY[0] == ENGINE_KEY_LEAD
        && PROTOTYPE_KEY[0] == ENGINE_KEY_LEAD
);

const _: () = assert!(std::mem::size_of::<BufferHeader>() == crate::codegen_abi::BYTES_STORE);
const _: () = assert!(std::mem::offset_of!(BufferHeader, link) == crate::codegen_abi::BYTES_LINK);
const _: () = assert!(
    crate::object::header::meta_form_alloc_bytes(0) == crate::codegen_abi::BYTES_VIEW_BAG_OWNER
);
const _: () = assert!(crate::gc_type_is_object!(
    crate::codegen_abi::GC_TYPE_OBJECT
));

#[inline(always)]
pub(crate) unsafe fn header(addr: usize) -> *mut crate::gc::GcHeader {
    crate::gc::header_from_trusted_user_ptr(addr as *const u8).cast_mut()
}

#[inline(always)]
pub(crate) fn is_view(addr: usize) -> bool {
    unsafe { crate::gc::is_byte_view_type((*header(addr)).obj_type) }
}

#[inline]
pub(crate) unsafe fn bag(addr: usize) -> *mut ObjectHeader {
    let link = (*(addr as *const BufferHeader)).link;
    if link != 0 && crate::gc_type_is_object!((*header(link)).obj_type) {
        link as *mut ObjectHeader
    } else {
        std::ptr::null_mut()
    }
}

pub(crate) unsafe fn own_slot(obj: *const ObjectHeader, key: &[u8]) -> Option<u32> {
    if obj.is_null() {
        return None;
    }
    let keys = crate::object::object_keys(obj);
    crate::object::keys_find_slot_by_bytes_resolved(keys, keys.count(), key)
}

/// Whether `bag` (non-null) holds a live own value under `key`.
pub(crate) unsafe fn bag_holds(bag: *const ObjectHeader, key: &[u8]) -> bool {
    own_slot(bag, key).is_some_and(|slot| {
        crate::object::field_get_set::js_object_get_key_field(bag, slot).bits()
            != crate::value::TAG_HOLE
    })
}

/// [`bag_holds`] for several keys, from one walk of `bag`'s key list. A null
/// `bag` holds none.
pub(crate) unsafe fn bag_holds_each<const N: usize>(
    bag: *const ObjectHeader,
    keys: [&[u8]; N],
) -> [bool; N] {
    if bag.is_null() {
        return [false; N];
    }
    let list = crate::object::object_keys(bag);
    crate::object::keys_find_slots_by_bytes_resolved(list, list.count(), keys).map(|slot| {
        slot.is_some_and(|slot| {
            crate::object::field_get_set::js_object_get_key_field(bag, slot).bits()
                != crate::value::TAG_HOLE
        })
    })
}

/// Whether the shape of `bag` (non-null) proves that none of `keys` is one
/// of its own keys: one pass over its key list comparing each key's bytes
/// (a view's bag usually holds one internal key, its materialized
/// `ArrayBuffer` or owner). `false` when the shape alone does not list the
/// keys (an overflow table) or a key matches, live or deleted: the caller
/// then asks the complete way. Allocation-free.
///
/// # Safety
/// `bag` is a live property bag.
#[inline(always)]
pub(crate) unsafe fn bag_lacks_each<const N: usize>(
    bag: *const ObjectHeader,
    keys: [&[u8]; N],
) -> bool {
    if crate::object::overflow::has_overflow(bag) {
        return false;
    }
    let Some(d) = crate::object::shapes::object_shape_descriptor(bag) else {
        return false;
    };
    if d.keys == 0 || d.logical_key_count == 0 {
        return true;
    }
    let (slots, len) =
        crate::object::keys_array_dense_slots(d.keys as usize as *const crate::array::ArrayHeader);
    if slots.is_null() || len < d.logical_key_count as usize {
        return false;
    }
    let mut sso = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    (0..d.logical_key_count as usize).all(|i| {
        let key = crate::JSValue::from_bits((*slots.add(i)).to_bits());
        match crate::string::js_string_key_bytes(key, &mut sso) {
            Some(stored) => !keys
                .iter()
                .any(|k| crate::string::key_bytes_equal(stored, k)),
            None => true,
        }
    })
}

/// Whether every string key of `bag` (non-null) is one of the engine's, and
/// none of them a `[[Prototype]]`: the cell then reads its members as one
/// without a bag. A Buffer whose `.buffer` was read has such a bag.
/// Allocation-free.
///
/// # Safety
/// `bag` is a live property bag.
unsafe fn bag_is_engine_only(bag: *const ObjectHeader) -> bool {
    if crate::object::overflow::has_overflow(bag) {
        return false;
    }
    let Some(d) = crate::object::shapes::object_shape_descriptor(bag) else {
        return false;
    };
    if d.keys == 0 || d.logical_key_count == 0 {
        return true;
    }
    let (slots, len) =
        crate::object::keys_array_dense_slots(d.keys as usize as *const crate::array::ArrayHeader);
    if slots.is_null() || len < d.logical_key_count as usize {
        return false;
    }
    let mut sso = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    (0..d.logical_key_count as usize).all(|i| {
        let key = JSValue::from_bits((*slots.add(i)).to_bits());
        crate::string::js_string_key_bytes(key, &mut sso).is_none_or(|stored| {
            stored.first() == Some(&ENGINE_KEY_LEAD) && stored != PROTOTYPE_KEY
        })
    })
}

pub(crate) unsafe fn bag_get(addr: usize, key: &[u8]) -> Option<f64> {
    let obj = bag(addr);
    let slot = own_slot(obj, key)?;
    let value = crate::object::field_get_set::js_object_get_key_field(obj, slot);
    (value.bits() != crate::value::TAG_HOLE).then(|| f64::from_bits(value.bits()))
}

/// Both the cell and its bytes are nonmoving. Bag allocation never moves them.
pub(crate) unsafe fn bag_ensure(addr: usize) -> *mut ObjectHeader {
    let existing = bag(addr);
    if !existing.is_null() {
        return existing;
    }
    let _suppress = crate::gc::GcSuppressScope::new();
    #[cfg(test)]
    if super::bytes::b4_sabotage("attach_moves_bytes") {
        super::header::externalize_on_attach_for_test(addr);
    }
    let cell = addr as *mut BufferHeader;
    let owner = (*cell).link;
    let obj = if is_view(addr) {
        // The owner is the bag's first key, born in inline slot 0 with its
        // final attributes, so `BYTES_VIEW_BAG_OWNER` reaches it in one load.
        #[cfg(test)]
        if super::bytes::b4_sabotage("view_bag_owner_not_first") {
            // Planted fault: another key is born first, so the owner is not
            // at `BYTES_VIEW_BAG_OWNER`.
            let obj = crate::object::js_object_alloc_null_proto(0, 0);
            object_define(obj, b"sabotage", 0.0, false);
            object_define(
                obj,
                VIEW_OWNER_KEY,
                crate::value::js_nanbox_pointer(owner as i64),
                true,
            );
            return attach_bag(cell, obj);
        }
        crate::object::alloc::object_alloc_null_proto_with_key_attrs(
            &[(
                VIEW_OWNER_KEY,
                crate::value::js_nanbox_pointer(owner as i64),
            )],
            &[crate::object::key_attrs::attr_bits_to_entry(hidden_attrs())],
        )
    } else {
        crate::object::js_object_alloc_null_proto(0, 0)
    };
    attach_bag(cell, obj)
}

unsafe fn attach_bag(cell: *mut BufferHeader, obj: *mut ObjectHeader) -> *mut ObjectHeader {
    let addr = cell as usize;
    crate::gc::satb_pre_store_ptr(std::ptr::addr_of!((*cell).link));
    // GC_STORE_AUDIT(BARRIERED): the sole raw-pointer child edge of a byte cell.
    (*cell).link = obj as usize;
    crate::gc::runtime_write_barrier_slot(
        addr,
        std::ptr::addr_of!((*cell).link) as usize,
        obj as u64,
    );
    obj
}

/// The attributes of an engine-owned bag key: neither writable, enumerable
/// nor configurable, at bag birth and at a later define alike.
fn hidden_attrs() -> u8 {
    #[cfg(test)]
    let writable = super::bytes::b4_sabotage("private_key_descriptor");
    #[cfg(not(test))]
    let writable = false;
    crate::object::PropertyAttrs::new(writable, false, writable).bits
}

pub(crate) unsafe fn object_define(obj: *mut ObjectHeader, key: &[u8], value: f64, hidden: bool) {
    let name = crate::string::js_string_from_bytes(key.as_ptr(), key.len() as u32);
    crate::object::object_ops::define_property_force_store_value(obj, name, value);
    if hidden {
        crate::object::descriptor_state::note_descriptor_target_edits(
            obj as usize,
            &[crate::object::key_attrs::AttrsEdit::Data(
                key,
                // Updates of an engine-owned key use the force-store funnel
                // above, including after freeze/preventExtensions.
                hidden_attrs(),
            )],
        );
    }
}

pub(crate) unsafe fn bag_set(addr: usize, key: &[u8], value: f64, hidden: bool) {
    let _suppress = crate::gc::GcSuppressScope::new();
    let obj = bag_ensure(addr);
    object_define(obj, key, value, hidden);
}

#[inline]
pub(crate) unsafe fn owner(addr: usize) -> usize {
    if !is_view(addr) {
        return addr;
    }
    let link = (*(addr as *const BufferHeader)).link;
    if crate::gc_type_is_object!((*header(link)).obj_type) {
        view_bag_owner(link)
    } else {
        link
    }
}

/// The owner a view's bag holds at its fixed first inline slot.
#[inline(always)]
pub(crate) unsafe fn view_bag_owner(bag: usize) -> usize {
    let value = *((bag + crate::codegen_abi::BYTES_VIEW_BAG_OWNER) as *const u64);
    JSValue::from_bits(value).as_pointer::<u8>() as usize
}

#[inline(always)]
pub(crate) unsafe fn owner_data(addr: usize) -> *mut u8 {
    let bytes = (addr as *mut u8).add(crate::codegen_abi::BYTES_STORE);
    if (*header(addr))._reserved & crate::codegen_abi::BYTES_OUT_OF_LINE != 0 {
        *(bytes as *const *mut u8)
    } else {
        bytes
    }
}

#[inline(always)]
pub(crate) unsafe fn element_size(addr: usize) -> usize {
    1usize << crate::codegen_abi::BYTES_ELEMENT_SHIFT[((*header(addr)).obj_type & 0x1f) as usize]
}

pub(crate) unsafe fn owner_byte_length(addr: usize) -> usize {
    (*(addr as *const BufferHeader)).length as usize * element_size(addr)
}

#[inline(always)]
pub(crate) unsafe fn set_length(addr: usize, len: u32) {
    (*(addr as *mut BufferHeader)).length = len;
}

pub(crate) unsafe fn clear_owner_extent(addr: usize) {
    let cell = addr as *mut BufferHeader;
    (*cell).length = 0;
    (*cell).capacity = 0;
}

pub(crate) unsafe fn length(addr: usize) -> usize {
    if !is_view(addr) {
        // Detach clears the owner's extent.
        return raw_length(addr) as usize;
    }
    view_length(addr).unwrap_or_default()
}

#[cold]
pub(crate) fn invalid_view() -> ! {
    crate::byte_cell_support::throw_type_error(
        b"Cannot perform operation on a detached or out-of-bounds ArrayBuffer",
    )
}

/// ValidateTypedArray distinguishes an invalid view from a live empty one.
pub(crate) unsafe fn validated_length(addr: usize) -> usize {
    checked_length(addr).unwrap_or_else(|_| invalid_view())
}

/// Subarray constructs a view at the original byte offset. A fixed-length
/// view that no longer fits can still produce a valid empty subarray there.
pub(super) unsafe fn subarray_length(addr: usize) -> usize {
    match checked_length(addr) {
        Ok(len) => len,
        Err(InvalidExtent::Detached) => invalid_view(),
        Err(InvalidExtent::Offset) if !is_shrunk_node_buffer(addr) => {
            crate::byte_cell_support::throw_range_error(b"Invalid typed array offset")
        }
        Err(InvalidExtent::Offset | InvalidExtent::Length) => 0,
    }
}

/// Whether `addr` is a Node `Buffer` whose store shrank below it. Its offset and
/// its length read 0, and node's `Buffer.prototype.slice` starts from those;
/// `%TypedArray%.prototype.subarray` starts from the view's own offset.
unsafe fn is_shrunk_node_buffer(addr: usize) -> bool {
    !super::is_uint8array_buffer(addr)
        && matches!(
            checked_length(addr),
            Err(InvalidExtent::Offset | InvalidExtent::Length)
        )
}

/// The byte offset in its owner that a subarray of `addr` starts from.
pub(super) unsafe fn view_offset(addr: usize) -> u32 {
    if is_view(addr) && !is_shrunk_node_buffer(addr) {
        (*(addr as *const BufferHeader)).capacity
    } else {
        0
    }
}

/// [`view_offset`], and the owner's bytes now.
pub(super) unsafe fn view_window(addr: usize) -> (usize, usize) {
    (view_offset(addr) as usize, owner_byte_length(owner(addr)))
}

enum InvalidExtent {
    Detached,
    Offset,
    Length,
}

#[inline]
unsafe fn checked_length(addr: usize) -> Result<usize, InvalidExtent> {
    if is_view(addr) {
        return view_length(addr);
    }
    if (*header(addr))._reserved & crate::codegen_abi::BYTES_DETACHED != 0 {
        return Err(InvalidExtent::Detached);
    }
    Ok(raw_length(addr) as usize)
}

#[inline]
unsafe fn view_length(addr: usize) -> Result<usize, InvalidExtent> {
    let cell = &*(addr as *const BufferHeader);
    let owning = owner(addr);
    if (*header(owning))._reserved & crate::codegen_abi::BYTES_DETACHED != 0 {
        return Err(InvalidExtent::Detached);
    }
    let available = owner_byte_length(owning);
    let remaining = available
        .checked_sub(cell.capacity as usize)
        .ok_or(InvalidExtent::Offset)?;
    let size = element_size(addr);
    if (*header(addr))._reserved & crate::codegen_abi::BYTES_LENGTH_TRACKING != 0 {
        Ok(remaining / size)
    } else if cell.length as usize * size <= remaining {
        Ok(cell.length as usize)
    } else {
        Err(InvalidExtent::Length)
    }
}

pub(crate) unsafe fn out_of_bounds(addr: usize) -> bool {
    if !is_view(addr) {
        return false;
    }
    let cell = &*(addr as *const BufferHeader);
    let owning = owner(addr);
    let available = owner_byte_length(owning);
    let offset = cell.capacity as usize;
    offset > available
        || ((*header(addr))._reserved & crate::codegen_abi::BYTES_LENGTH_TRACKING == 0
            && cell.length as usize * element_size(addr) > available - offset)
}

/// An owner byte cell's extent and bytes, wherever they live (inline after
/// the store, or out of line): `(length, capacity, the capacity bytes)`.
/// `None` for a view. CTEVAL images an out-of-line owner in its inline form
/// and verify compares owners by these.
///
/// # Safety
/// `addr` is a live byte cell.
pub(crate) unsafe fn owner_extent(addr: usize) -> Option<(u32, u32, &'static [u8])> {
    if is_view(addr) {
        return None;
    }
    let cell = &*(addr as *const BufferHeader);
    let bytes = std::slice::from_raw_parts(owner_data(addr), cell.capacity as usize);
    Some((cell.length, cell.capacity, bytes))
}

pub(crate) unsafe fn data(addr: usize) -> *mut u8 {
    if is_view(addr) {
        owner_data(owner(addr)).add((*(addr as *const BufferHeader)).capacity as usize)
    } else {
        owner_data(addr)
    }
}

pub(crate) fn new_view(
    brand: u8,
    source: usize,
    offset: u32,
    length: u32,
    tracking: bool,
) -> *mut BufferHeader {
    let _suppress = crate::gc::GcSuppressScope::new();
    unsafe {
        let owning = owner(source);
        let offset = offset
            .checked_add(if is_view(source) {
                (*(source as *const BufferHeader)).capacity
            } else {
                0
            })
            .expect("view offset overflow");
        let _ = crate::object::shape_rule3::checked_plus_four_word(
            offset,
            b"Invalid typed array length",
        );
        let cell =
            super::header::alloc_cell(crate::codegen_abi::BYTES_STORE, (brand & !0x20) | 0x20)
                as *mut BufferHeader;
        (*cell).length = length;
        (*cell).capacity = offset;
        (*cell).link = owning;
        if tracking && (brand & 0x1f == 14 || super::is_resizable_buffer(owning)) {
            (*header(cell as usize))._reserved |= crate::codegen_abi::BYTES_LENGTH_TRACKING;
        }
        crate::gc::runtime_write_barrier_slot(
            cell as usize,
            std::ptr::addr_of!((*cell).link) as usize,
            owning as u64,
        );
        // Asked inside the no-collect region: its end runs what is owed.
        crate::gc::old_birth_point();
        cell
    }
}

/// Initialization and provenance at the one store entry. PoolCopy/PoolUnsafe
/// identify precisely the copying Buffer.from, allocUnsafe and concat paths.
pub(crate) enum Init<'a> {
    Zero,
    Uninit,
    Copy(&'a [u8]),
    PoolCopy,
    PoolUnsafe,
    AdoptVec(Vec<u8>),
    AdoptBacking(super::backing::Backing),
    Foreign(*mut u8),
    Shared,
}

fn store_alloc_cell(brand: u8, len: u32, init: Init<'_>) -> *mut BufferHeader {
    use super::backing::Backing;
    use crate::gc::ByteStorePlacement;
    super::bytes::assert_allocation_allowed();
    let size = 1usize << crate::codegen_abi::BYTES_ELEMENT_SHIFT[(brand & 0x1f) as usize];
    let byte_len = (len as usize)
        .checked_mul(size)
        .filter(|&n| n <= crate::object::shape_rule3::MAX_PLUS_FOUR_WORD as usize)
        .unwrap_or_else(|| {
            crate::typedarray_hook_slots::throw_range_error(b"Array buffer allocation failed")
        });
    let placement = crate::gc::byte_store_placement(brand, &init, byte_len);
    // DOM import must replace storage without moving the actual owner or its
    // views. Reserve the in-cell native owner footer from birth, even for tiny
    // byte arrays whose ArrayBuffer alias is materialized only later.
    #[cfg(feature = "native-host-objects")]
    let placement = if crate::gc::host_active()
        && matches!(
            brand,
            crate::gc::GC_TYPE_BUFFER_UINT8ARRAY | crate::gc::GC_TYPE_BUFFER_ARRAY_BUFFER
        ) {
        ByteStorePlacement::Native
    } else {
        placement
    };
    #[cfg(test)]
    let placement = if super::bytes::native_copy_fixture() {
        ByteStorePlacement::Native
    } else if super::bytes::sabotage("large_inline") {
        ByteStorePlacement::Inline
    } else {
        placement
    };
    let capacity = byte_len as u32;
    #[cfg(perry_gc_instruments)]
    crate::wpfacts_check::family::byte_cell_born(brand, len);
    let ptr = match init {
        Init::Shared => {
            assert_eq!(brand, crate::gc::GC_TYPE_BUFFER_SHARED_ARRAY_BUFFER);
            return crate::shared_sab::alloc_shared_sab_impl(capacity);
        }
        Init::Foreign(data) => super::header::alloc_foreign(brand, data, len),
        Init::AdoptBacking(backing) => super::header::alloc_backing(brand, backing, len),
        init => {
            let ptr = match placement {
                ByteStorePlacement::PoolView { size } => super::pool::alloc_view(size, len),
                ByteStorePlacement::Native => {
                    let backing = match init {
                        Init::Zero => Backing::zeroed(capacity),
                        Init::Copy(body) => {
                            assert_eq!(body.len(), byte_len);
                            unsafe { Backing::copy(body.as_ptr(), capacity) }
                        }
                        Init::AdoptVec(body) => {
                            assert_eq!(body.len(), byte_len);
                            #[cfg(test)]
                            let body = if super::bytes::sabotage("adopt_copy") {
                                body.clone()
                            } else {
                                body
                            };
                            Backing::from_vec(body)
                        }
                        _ => Backing::uninit(capacity),
                    };
                    return super::header::alloc_backing(brand, backing, len);
                }
                ByteStorePlacement::Inline => super::header::alloc_inline(brand, capacity, len),
            };
            unsafe {
                match init {
                    Init::Zero => std::ptr::write_bytes(data(ptr as usize), 0, byte_len),
                    Init::Copy(body) => {
                        assert_eq!(body.len(), byte_len);
                        std::ptr::copy_nonoverlapping(body.as_ptr(), data(ptr as usize), byte_len);
                    }
                    Init::AdoptVec(body) => {
                        assert_eq!(body.len(), byte_len);
                        std::ptr::copy_nonoverlapping(body.as_ptr(), data(ptr as usize), byte_len);
                    }
                    Init::Uninit | Init::PoolCopy | Init::PoolUnsafe => (),
                    _ => unreachable!(),
                }
            }
            ptr
        }
    };
    // The cell and its bytes are complete, and `ptr` is in this frame.
    crate::gc::old_birth_point();
    ptr
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;

#[inline(always)]
pub(crate) unsafe fn capacity(addr: usize) -> u32 {
    (*(addr as *const BufferHeader)).capacity
}
#[inline(always)]
pub(crate) unsafe fn initialize_shared_block(cell: *mut BufferHeader, size: u32) {
    // GC_STORE_AUDIT(POINTER_FREE): BufferHeader initialization contains u32 length/capacity and link=0; no pointer bits are installed.
    std::ptr::write(
        cell,
        BufferHeader {
            length: size,
            capacity: size,
            link: 0,
        },
    );
}
#[cfg(test)]
pub(crate) unsafe fn raw_link(addr: usize) -> usize {
    (*(addr as *const BufferHeader)).link
}
#[cfg(test)]
pub(crate) unsafe fn set_test_link(addr: usize, link: usize) {
    (*(addr as *mut BufferHeader)).link = link;
}

#[cfg(test)]
pub(crate) fn alloc_test(brand: u8, capacity: u32) -> *mut BufferHeader {
    let cell = store_alloc(brand, capacity, Init::Uninit);
    unsafe {
        set_length(cell as usize, 0);
    }
    cell
}

/// The stored element count, before view bounds/length-tracking resolution.
#[inline(always)]
pub(crate) unsafe fn raw_length(addr: usize) -> u32 {
    (*(addr as *const BufferHeader)).length
}
/// The collector alone rewrites this edge; callers never expose a derived byte pointer.
#[inline(always)]
pub(crate) unsafe fn gc_link_slot(addr: usize) -> Option<*mut usize> {
    let cell = addr as *mut BufferHeader;
    ((*cell).link != 0).then(|| std::ptr::addr_of_mut!((*cell).link))
}

#[cfg(test)]
pub(crate) unsafe fn sabotage_inline_copy(value: f64, input: &[u8]) {
    // Restore the old +8 copy so the witness detects pointer-word corruption.
    let cell = JSValue::from_bits(value.to_bits())
        .as_pointer::<u8>()
        .cast_mut();
    std::ptr::copy_nonoverlapping(input.as_ptr(), cell.add(8), input.len());
}

/// The one birth of every byte cell that is a JavaScript value (typed arrays,
/// Buffer, ArrayBuffer, SharedArrayBuffer, a DataView's backing), whoever asks
/// for it. A program whose compile claimed that it never creates or observes
/// a byte cell (`family_reach`: the typed-array group is then not installed)
/// aborts here instead of running on with a value the rest of the group
/// cannot serve (`family_never`); one load and one test per birth.
/// `#[inline(never)]`: this symbol is the seed of the call-graph check that
/// keeps the realm's declared births complete (perry-gc-effects `births`).
///
/// Declared at the end of the file, with the allocation itself kept in place
/// as [`store_alloc_cell`], so that no line above moves.
#[inline(never)]
pub(crate) fn store_alloc(brand: u8, len: u32, init: Init<'_>) -> *mut BufferHeader {
    crate::family_never::byte_cell_birth();
    store_alloc_cell(brand, len, init)
}

/// Only the memory may detach this ArrayBuffer. This is independent of
/// Node's `markAsUntransferable`, which JavaScript can query.
const WASM_MEMORY: u16 = 1 << 6;

pub(crate) fn wasm_memory_buffer(data: *mut u8, len: u32) -> *mut BufferHeader {
    let buffer = store_alloc(
        crate::gc::GC_TYPE_BUFFER_ARRAY_BUFFER,
        len,
        Init::Foreign(data),
    );
    assert!(!buffer.is_null(), "a foreign ArrayBuffer cell");
    unsafe { (*header(buffer as usize))._reserved |= WASM_MEMORY };
    buffer
}

pub(crate) fn is_wasm_memory_buffer(addr: usize) -> bool {
    layout::byte_cell_type(addr) == Some(crate::gc::GC_TYPE_BUFFER_ARRAY_BUFFER)
        && unsafe { (*header(addr))._reserved & WASM_MEMORY != 0 }
}

/// A zeroed typed-array cell that is a private workspace of the runtime and
/// is never handed to JavaScript: the two buffers of a comparator sort of more
/// than 64 elements (`array::sort`, the only module that can build the
/// [`ScratchWorkspace`](crate::array::ScratchWorkspace) it takes). It is no
/// birth of a value, so it is the one entry that does not test the family
/// claim: any program sorts.
/// `#[inline(never)]`: the births check cuts its walk at this symbol.
#[inline(never)]
pub(crate) fn store_alloc_scratch(
    _: crate::array::ScratchWorkspace,
    kind: u8,
    len: u32,
) -> *mut BufferHeader {
    store_alloc_cell(
        crate::typedarray_hook_slots::type_for_kind(kind),
        len,
        Init::Zero,
    )
}

/// The bytes of the cell at `addr` when it owns no property a program can see
/// and its owner is unshared JavaScript memory of a fixed length that is still
/// attached.
#[inline(always)]
pub(super) unsafe fn plain_span(addr: usize) -> Option<(*mut u8, usize)> {
    use crate::codegen_abi::{BYTES_DETACHED, BYTES_RESIZABLE, BYTES_TYPE_BASE};
    let cell = &*(addr as *const BufferHeader);
    let view = is_view(addr);
    let mut owner = if view { cell.link } else { addr };
    // The link is a view's owner cell, or a property bag.
    if cell.link != 0 && crate::gc_type_is_object!((*header(cell.link)).obj_type) {
        if !bag_is_engine_only(cell.link as *const ObjectHeader) {
            return None;
        }
        if view {
            owner = view_bag_owner(cell.link);
        }
    }
    let offset = if view { cell.capacity as usize } else { 0 };
    let owner_header = &*header(owner);
    let plain = owner_header.obj_type & 0xe0 == BYTES_TYPE_BASE
        && owner_header._reserved & (BYTES_RESIZABLE | BYTES_DETACHED) == 0
        && !matches!(
            owner_header.obj_type,
            crate::gc::GC_TYPE_BUFFER_SHARED_ARRAY_BUFFER | crate::gc::GC_TYPE_NATIVE_ARENA_OWNER
        );
    plain.then(|| (owner_data(owner).add(offset), cell.length as usize))
}
