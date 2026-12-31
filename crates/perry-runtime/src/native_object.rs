//! Objects of native files (`"use native"`) in regular code.
//!
//! Regular code holds such an object as a native handle that borrows its
//! address. The same object always gives the same handle while that handle is
//! alive, because `===`, `Map`, `Set` and `WeakMap` compare the handle. That
//! needs a table from the object to its handle.
//!
//! The table holds the handles weakly. A handle is a `gc_malloc` cell, so it
//! never moves, and a collection takes the dead ones out of the table before
//! it frees any (`gc::dead_owner::DEAD_KEY_PRUNES`).

use std::cell::RefCell;

use crate::byte_cell_support::TypedArrayCell;
use crate::fast_hash::FastKeyHashMap;
use crate::native_handle::NativeHandleHeader;

/// The live handle of each object, by the address of its cell.
pub(crate) type Handles = FastKeyHashMap<NativeObject, usize>;

/// A struct and its first field have the same address, so the class is part
/// of the key.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct NativeObject {
    address: u64,
    type_id: u64,
}

crate::perry_thread_local! {
    static HANDLES: RefCell<Option<Handles>> =
        const { RefCell::new(None) };
}

fn boxed(cell: usize) -> f64 {
    f64::from_bits(crate::value::JSValue::pointer(cell as *const u8).bits())
}

fn living_handle(object: NativeObject) -> Option<f64> {
    let cell = HANDLES
        .try_with(|handles| handles.borrow().as_ref()?.get(&object).copied())
        .ok()??;
    let header = cell as *const NativeHandleHeader;
    // SAFETY: every cell in the table is alive: a collection removes the
    // others before it frees them.
    let (is_open, address) = unsafe { ((*header).finalized == 0, (*header).resource_ptr as u64) };
    if !is_open || address != object.address {
        return None;
    }
    let value = boxed(cell);
    // The table does not keep the cell alive, so a collection that is running
    // has to hear that the program holds it again.
    crate::gc::gc_weak_read_shade(value.to_bits());
    Some(value)
}

/// The handle of the object at `address`, or `null`.
#[unsafe(no_mangle)]
pub extern "C" fn js_native_object_handle(
    address: i64,
    type_id: i64,
    class_name: *const u8,
    class_name_len: i64,
) -> f64 {
    if address == 0 {
        return f64::from_bits(crate::value::TAG_NULL);
    }
    let object = NativeObject {
        address: address as u64,
        type_id: type_id as u64,
    };
    if let Some(value) = living_handle(object) {
        return value;
    }
    #[cfg(feature = "external-gc")]
    if crate::gc::host_active() {
        crate::native_handle::throw_type_error(
            "Objects of native files are not available with this garbage collector",
        );
    }
    // This can collect, which uses the table, so nothing borrows it here.
    let value = crate::native_handle::js_native_handle_new_borrowed(
        address,
        type_id,
        0,
        crate::native_handle::THREAD_CREATOR.into(),
        class_name,
        class_name_len,
    );
    let cell = crate::value::JSValue::from_bits(value.to_bits()).as_pointer::<u8>() as usize;
    let _ = HANDLES.try_with(|handles| {
        handles
            .borrow_mut()
            .get_or_insert_with(Handles::default)
            .insert(object, cell)
    });
    value
}

/// The address of an object that regular code passes back.
#[unsafe(no_mangle)]
pub extern "C" fn js_native_object_address(value: f64, type_id: i64, nullable: i32) -> i64 {
    if nullable != 0 && value.to_bits() == crate::value::TAG_NULL {
        return 0;
    }
    crate::native_handle::js_native_handle_unwrap(
        value,
        type_id,
        0,
        crate::native_handle::OWNERSHIP_BORROWED.into(),
        crate::native_handle::THREAD_CREATOR.into(),
    )
}

/// The array itself: every value a program made with a typed array's
/// constructor, and every `Buffer`. Its class and bytes take this one test.
#[inline]
fn typed_array_cell(value: f64) -> Option<TypedArrayCell> {
    let value = crate::value::JSValue::from_bits(value.to_bits());
    TypedArrayCell::admit(
        value
            .is_pointer()
            .then(|| value.as_pointer::<u8>() as usize)?,
    )
}

/// The first element of a typed array that a native function works on until it
/// returns. `kind` is the class it takes; `null` gives 0 where it may.
#[unsafe(no_mangle)]
pub extern "C" fn js_native_number_array_data(value: f64, kind: i32, nullable: i32) -> i64 {
    if nullable != 0 && value.to_bits() == crate::value::TAG_NULL {
        return 0;
    }
    // A detached array has no memory, but it is not `null` either.
    const NO_ELEMENTS: i64 = 16;
    if let Some(cell) = typed_array_cell(value)
        && i32::from(cell.kind()) == kind
    {
        return crate::buffer::bytes::span_of_cell(&cell)
            .map_or(NO_ELEMENTS, |span| span.ptr as i64);
    }
    let brand = crate::object::view_brand::view_brand(value).filter(|brand| brand.has_storage());
    if brand
        .and_then(|brand| brand.typed_array_kind())
        .map(i32::from)
        != Some(kind)
    {
        crate::native_handle::throw_type_error(
            "Expected a typed array of the class the native function declares",
        );
    }
    crate::buffer::bytes::no_gc(|_| {
        crate::buffer::bytes::span(value, false).map_or(NO_ELEMENTS, |span| span.ptr as i64)
    })
}

/// How many elements that array has.
#[unsafe(no_mangle)]
pub extern "C" fn js_native_number_array_length(value: f64) -> u32 {
    if let Some(cell) = typed_array_cell(value) {
        return crate::buffer::bytes::span_of_cell(&cell).map_or(0, |_| cell.length());
    }
    let kind = crate::object::view_brand::view_brand(value).and_then(|b| b.typed_array_kind());
    let Some(kind) = kind else {
        return 0;
    };
    let bytes = crate::buffer::bytes::no_gc(|_| {
        crate::buffer::bytes::span(value, false).map_or(0, |span| span.len)
    });
    let length = bytes / crate::typedarray::elem_size_for_kind(kind);
    u32::try_from(length).unwrap_or_else(|_| {
        crate::native_handle::throw_type_error("A native function takes at most 2^32 - 1 elements")
    })
}

/// Takes the handles this collection found dead out of the table.
pub(crate) fn prune_dead_handles(is_dead: &dyn Fn(usize) -> bool) {
    let _ = HANDLES.try_with(|handles| {
        let mut handles = handles.borrow_mut();
        let Some(table) = handles.as_mut() else {
            return;
        };
        table.retain(|_, cell| !is_dead(*cell));
        // An empty table costs the next collections nothing.
        if table.is_empty() {
            *handles = None;
        }
    });
}

/// A collection is about to free `handle`, so the table must not name it.
#[cfg(debug_assertions)]
pub(crate) unsafe fn assert_not_in_table(handle: *const NativeHandleHeader) {
    let object = NativeObject {
        address: (*handle).resource_ptr as u64,
        type_id: (*handle).type_id,
    };
    let _ = HANDLES.try_with(|handles| {
        let handles = handles.borrow();
        let cell = handles.as_ref().and_then(|table| table.get(&object));
        assert_ne!(
            cell.copied(),
            Some(handle as usize),
            "a dead handle is still in the table of native objects"
        );
    });
}

/// Replaces the table of this thread and returns the old one.
#[cfg(test)]
pub(crate) fn replace_table(table: Option<Handles>) -> Option<Handles> {
    HANDLES.with(|handles| handles.replace(table))
}

#[cfg(test)]
pub(crate) fn table_len() -> usize {
    HANDLES.with(|handles| handles.borrow().as_ref().map_or(0, |table| table.len()))
}
