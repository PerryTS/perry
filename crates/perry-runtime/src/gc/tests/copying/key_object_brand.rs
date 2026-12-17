//! An asymmetric `KeyObject` is a heap string branded in its own header.

use super::*;

const TEXT: &[u8] = b"-----BEGIN PUBLIC KEY-----";

fn string_bits() -> u64 {
    let s = crate::string::js_string_from_bytes(TEXT.as_ptr(), TEXT.len() as u32);
    crate::value::js_nanbox_string(s as i64).to_bits()
}

#[test]
fn the_brand_moves_with_the_key_and_stays_off_other_strings() {
    let _guard = CopyingNurseryTestGuard::new(2);
    let meta = |bits| crate::string::asymmetric_key_meta(f64::from_bits(bits));

    let key = string_bits();
    unsafe { crate::string::mark_as_asymmetric_key((key & POINTER_MASK) as *mut _, 2, 12) };
    js_shadow_slot_set(0, key);
    js_shadow_slot_set(1, string_bits());
    assert_eq!(meta(key), Some((2, 12)));

    collect_minor_trace(GcTriggerKind::Direct);

    assert_ne!(js_shadow_slot_get(0), key, "the key must have moved");
    assert_eq!(meta(js_shadow_slot_get(0)), Some((2, 12)));
    assert_eq!(meta(js_shadow_slot_get(1)), None);

    js_shadow_slot_set(0, crate::value::TAG_UNDEFINED);
    js_shadow_slot_set(1, crate::value::TAG_UNDEFINED);
}
