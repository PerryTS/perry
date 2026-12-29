//! Collector-level coverage for the adaptive tenuring threshold
//! (gc/tenuring.rs): the copying minor must stop re-copying a saturated
//! survivor cohort by lowering the promotion age when Eden survivor influx
//! is heavy, and must restore the power-on age when the influx subsides.
//! Pure-formula coverage lives in `gc::tenuring::tests`; this file drives
//! real copying minors end to end.

use super::super::super::*;
use super::super::support::*;

const SLOTS: u32 = 340;

/// One rooted ~4 KB heap string per slot: comfortably under the 16 KB
/// large-object threshold (so it is nursery-allocated and copyable), while
/// 340 of them (~1.4 MB) exceed the 1 MB desired survivor size, which is
/// what makes the influx "heavy".
fn fill_slots_with_heavy_influx() {
    for slot in 0..SLOTS {
        let payload = vec![b'a' + (slot % 26) as u8; 4096];
        let s = crate::string::js_string_from_bytes(payload.as_ptr(), payload.len() as u32);
        js_shadow_slot_set(slot, string_bits(s as usize));
    }
}
