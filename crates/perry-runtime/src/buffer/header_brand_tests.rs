//! #10694: a buffer's flavor is its GC type byte. These pin the properties the
//! old address-keyed registries could not give, and the guards the header read
//! needs that a table lookup did not.

use super::header::*;
use crate::gc::{GC_TYPE_BUFFER, GC_TYPE_BUFFER_UINT8ARRAY};

fn brand(addr: usize) -> Option<u8> {
    buffer_family_type(addr)
}

/// A brand written on one thread is read on another with no publication step:
/// it is in the cell. The old design needed process-global `EXTERNAL_*` sets
/// (and a latch that every inserter had to arm, #9176) for exactly this case,
/// because perry-stdlib produces branded bytes off the main thread.
#[test]
fn a_brand_written_on_one_thread_is_seen_on_another() {
    let u8a = super::store::alloc_test(GC_TYPE_BUFFER_UINT8ARRAY, 8) as usize;
    assert!(is_uint8array_buffer(u8a));
    assert_eq!(brand(u8a), Some(GC_TYPE_BUFFER_UINT8ARRAY));
    let seen_elsewhere = std::thread::spawn(move || (is_uint8array_buffer(u8a), brand(u8a)))
        .join()
        .expect("probe thread");
    assert_eq!(seen_elsewhere, (true, Some(GC_TYPE_BUFFER_UINT8ARRAY)));
}

/// Persistent symbols have an honest GC_TYPE_SYMBOL prefix. Brand probes
/// consult that prefix even when payload bytes resemble a BufferHeader.
#[test]
fn a_persistent_symbol_is_rejected_by_its_header_brand() {
    let symbol = crate::symbol::well_known_symbol("iterator");
    let addr = symbol as usize;
    let header = unsafe { crate::gc::header_from_trusted_user_ptr(symbol.cast()) };
    assert_eq!(unsafe { (*header).obj_type }, crate::gc::GC_TYPE_SYMBOL);
    assert!(!is_registered_buffer(addr));
    assert!(!is_uint8array_buffer(addr));
    assert_eq!(crate::typedarray::lookup_typed_array_kind(addr), None);
}

/// A real buffer's payload is never used to screen its header brand.
#[test]
fn a_buffer_whose_length_word_equals_the_symbol_magic_is_still_a_buffer() {
    let buf = buffer_alloc(8);
    let saved = unsafe { super::store::length(buf as usize) as u32 };
    unsafe {
        super::store::set_length(buf as usize, crate::symbol::SYMBOL_MAGIC);
    }
    let seen = is_registered_buffer(buf as usize);
    unsafe {
        super::store::set_length(buf as usize, saved);
    }
    assert!(seen);
}
