//! TransferArrayBuffer for the buffer behind a view, as WHATWG byte streams
//! do it (`enqueue`, BYOB `read(view)`, `respond`, `respondWithNewView`).
//!
//! The entry points take a NaN-boxed value and validate it, so stdlib can
//! detach through them; [`detach_array_buffer`] itself stays crate-internal.
//! The bytes move to a fresh ArrayBuffer of the same byteLength (and the same
//! `maxByteLength` when the source is resizable) and the source is detached,
//! which empties every view over it. Bytes that cannot leave their cell
//! (inline, addon-owned or pinned) are copied instead.

use super::*;

/// Why a view's buffer cannot be transferred. Callers map each case to the
/// error their API throws: Node's byte streams use `ERR_INVALID_STATE` for
/// `Detached` and `Empty` (and check a zero-length view themselves), `ERR_INVALID_ARG_VALUE` for `Shared`, and the
/// plain TypeError [`UNTRANSFERABLE_MESSAGE`] for `Untransferable`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransferRefusal {
    /// Not a TypedArray, DataView or Buffer.
    NotAView,
    /// The buffer is already detached.
    Detached,
    /// The buffer has byteLength 0, or the view is out of its bounds. A
    /// zero-length view over a non-empty buffer transfers.
    Empty,
    /// The buffer is a SharedArrayBuffer.
    Shared,
    /// `markAsUntransferable` (the Buffer pool), a detach key, a
    /// WebAssembly.Memory's buffer or a NativeArena.
    Untransferable,
}

/// V8's TypeError for an ArrayBuffer that cannot be detached.
pub const UNTRANSFERABLE_MESSAGE: &str = "ArrayBuffer is not detachable and could not be cloned.";

/// The class of the view [`transfer_view`] returns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransferAs {
    /// The source view's own class and element length.
    Same,
    /// A Uint8Array over the source view's bytes (a byte stream's queue entry).
    Uint8Array,
}

fn view_cell(value: f64) -> Option<usize> {
    let jv = crate::value::JSValue::from_bits(value.to_bits());
    if !jv.is_pointer() {
        return None;
    }
    let addr = jv.as_pointer::<u8>() as usize;
    let ty = super::header::byte_cell_type(addr)?;
    let base = ty & !crate::codegen_abi::BYTES_TYPE_VIEW;
    let buffer_itself = base == crate::gc::GC_TYPE_BUFFER_ARRAY_BUFFER
        || base == crate::gc::GC_TYPE_BUFFER_SHARED_ARRAY_BUFFER;
    (!buffer_itself).then_some(addr)
}

/// Whether `view` is a view over a SharedArrayBuffer.
pub fn is_shared_view(view: f64) -> bool {
    view_cell(view).is_some_and(|addr| is_shared_array_buffer(unsafe { super::store::owner(addr) }))
}

/// Whether some user-reachable name of `owner`'s buffer refuses a detach: the
/// owner cell, or the ArrayBuffer alias a typed-array owner materialized.
fn refuses_detach(owner: usize) -> bool {
    #[cfg(feature = "native-host-objects")]
    if super::external::has_detach_key(owner) {
        return true;
    }
    // Only `dispose` ends a NativeArena's bytes: native code may hold them.
    if unsafe { (*super::store::header(owner)).obj_type } == crate::gc::GC_TYPE_NATIVE_ARENA_OWNER
        || is_untransferable_buffer(owner)
    {
        return true;
    }
    let alias = unsafe { super::store::bag_get(owner, super::store::ARRAY_BUFFER_KEY) };
    alias.is_some_and(crate::clone_markers::is_untransferable)
}

/// Detach the live, detachable buffer `source` names and return a fresh
/// ArrayBuffer that holds its bytes, of the same byteLength and maxByteLength.
pub(super) fn transfer_bytes(source: &crate::gc::RuntimeHandle<'_>) -> *mut BufferHeader {
    // Neither cell moves (old arena); `source` only keeps the bytes alive
    // while the copy's destination allocates.
    let owner =
        source.with_mut_ptr::<BufferHeader, _>(|p| unsafe { super::store::owner(p as usize) });
    let max = resizable_max_byte_length(owner);
    if let Some(dst) = super::header::move_owned_backing(owner) {
        detach_array_buffer(owner);
        if let Some(max_byte_length) = max {
            // A resizable owner's capacity is its maxByteLength, and the
            // capacity travels with the bytes.
            debug_assert_eq!(
                unsafe { super::store::capacity(dst as usize) },
                max_byte_length
            );
            super::header::set_resizable(dst as usize, ResizableInfo { max_byte_length });
        }
        return dst;
    }
    let length = unsafe { super::store::owner_byte_length(owner) };
    let dst = match max {
        Some(max) => super::resizable::alloc_resizable_array_buffer(length as i32, max as i32),
        None => super::from::zeroed_array_buffer_storage(length as i32),
    };
    super::bytes::no_gc(|scope| unsafe {
        let from = super::bytes::bytes(crate::value::js_nanbox_pointer(owner as i64), scope);
        let to = super::bytes::bytes_mut(crate::value::js_nanbox_pointer(dst as i64), scope);
        if let (Ok(from), Ok(to)) = (from, to) {
            to.copy_from_slice(from);
        }
    });
    detach_array_buffer(owner);
    dst
}

/// Transfer `view`'s buffer: return a view of `shape` over a fresh buffer
/// holding the same bytes, at the same byteOffset and byteLength, and detach
/// the source buffer. Nothing is changed when it refuses.
pub fn transfer_view(view: f64, shape: TransferAs) -> Result<f64, TransferRefusal> {
    let addr = view_cell(view).ok_or(TransferRefusal::NotAView)?;
    let owner = unsafe { super::store::owner(addr) };
    if is_detached_buffer(addr) {
        return Err(TransferRefusal::Detached);
    }
    if is_shared_array_buffer(owner) {
        return Err(TransferRefusal::Shared);
    }
    if refuses_detach(owner) {
        return Err(TransferRefusal::Untransferable);
    }
    let (elements, element_size, buffer_len) = unsafe {
        (
            super::store::length(addr),
            super::store::element_size(addr),
            super::store::owner_byte_length(owner),
        )
    };
    if buffer_len == 0 || super::view::is_out_of_bounds_view(addr) {
        return Err(TransferRefusal::Empty);
    }
    let byte_offset = super::view::byte_offset_of(addr);
    // The bytes of a tracking view may end before its buffer's: a Uint8Array
    // over them has a fixed length.
    let tracking = shape == TransferAs::Same && super::view::is_length_tracking(addr);
    let brand = match shape {
        TransferAs::Same => unsafe { (*super::store::header(addr)).obj_type },
        TransferAs::Uint8Array => crate::gc::GC_TYPE_BUFFER_UINT8ARRAY,
    };
    let length = match shape {
        TransferAs::Same => elements,
        TransferAs::Uint8Array => elements * element_size,
    };

    let handles = crate::gc::RuntimeHandleScope::new();
    let source = handles.root_raw_mut_ptr(addr as *mut BufferHeader);
    let dst = transfer_bytes(&source) as usize;
    let out = super::store::new_view(brand, dst, byte_offset, length as u32, tracking);
    Ok(crate::value::js_nanbox_pointer(out as i64))
}

/// A view of `class_of`'s class over `view`'s buffer, at `view`'s byteOffset,
/// covering its first `byte_len` bytes (rounded down to whole elements). No
/// transfer: it aliases `view`'s buffer. `None` when either value is not a
/// view, `view` is detached, or the range passes the end of the buffer.
pub fn view_prefix(view: f64, byte_len: usize, class_of: f64) -> Option<f64> {
    let byte_offset = super::view::byte_offset_of(view_cell(view)?) as usize;
    view_range(view, byte_offset, byte_len, Some(class_of))
}

/// [`view_prefix`] from `byte_offset` of the buffer, which is a multiple of
/// the class's element size; a Uint8Array without a `class_of`.
pub fn view_range(
    view: f64,
    byte_offset: usize,
    byte_len: usize,
    class_of: Option<f64>,
) -> Option<f64> {
    let addr = view_cell(view)?;
    if is_detached_buffer(addr) {
        return None;
    }
    let owner = unsafe { super::store::owner(addr) };
    if byte_offset + byte_len > unsafe { super::store::owner_byte_length(owner) } {
        return None;
    }
    let (brand, element_size) = match class_of {
        Some(class) => {
            let class = view_cell(class)?;
            unsafe {
                (
                    (*super::store::header(class)).obj_type,
                    super::store::element_size(class),
                )
            }
        }
        None => (crate::gc::GC_TYPE_BUFFER_UINT8ARRAY, 1),
    };
    let length = (byte_len / element_size) as u32;
    let out = super::store::new_view(brand, owner, byte_offset as u32, length, false);
    Some(crate::value::js_nanbox_pointer(out as i64))
}

/// node's `_uint8ArrayToBuffer`: a Buffer over the memory that `view` shows
/// now, which is empty when its buffer is detached or ends before it.
pub(crate) fn view_as_buffer(view: f64) -> Option<f64> {
    let addr = view_cell(view)?;
    let (offset, length) = if super::view::is_out_of_bounds_view(addr) {
        (0, 0)
    } else {
        view_extent(view).map_or((0, 0), |(offset, length, _)| (offset, length))
    };
    let owner = unsafe { super::store::owner(addr) };
    let brand = crate::gc::GC_TYPE_BUFFER;
    let out = super::store::new_view(brand, owner, offset as u32, length as u32, false);
    Some(crate::value::js_nanbox_pointer(out as i64))
}

/// `view`'s byteOffset, byteLength and its buffer's byteLength; `None` when
/// it is not a view or its buffer is detached.
pub fn view_extent(view: f64) -> Option<(usize, usize, usize)> {
    let addr = view_cell(view)?;
    if is_detached_buffer(addr) {
        return None;
    }
    unsafe {
        let owner = super::store::owner(addr);
        Some((
            super::view::byte_offset_of(addr) as usize,
            super::store::length(addr) * super::store::element_size(addr),
            super::store::owner_byte_length(owner),
        ))
    }
}

#[cfg(test)]
#[path = "transfer_view_tests.rs"]
mod tests;
