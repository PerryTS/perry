//! Object model step 5: the probe's derived key index must keep answering
//! after a copying collection moves the keys its record's list holds. A
//! symbol and a plain string are arena objects that move; the index compares
//! the list's own (rewritten) words, never a copy taken when it was derived.
use super::*;

const STRING_TAG: u64 = 0x7FFF_0000_0000_0000;

unsafe fn probe(obj: usize, key_bits: u64, hash: u64) -> u64 {
    crate::object::layout_probe::perry_probe_get(
        crate::object::layout_probe::test_dir(),
        (obj - perry_abi::RECEIVER_HANDLE_FLOOR) as i64,
        key_bits,
        hash,
    )
    .to_bits()
}

unsafe fn list_word(obj: usize, pos: usize) -> u64 {
    crate::object::layout_probe::test_list_word(obj as *const crate::object::ObjectHeader, pos)
}
