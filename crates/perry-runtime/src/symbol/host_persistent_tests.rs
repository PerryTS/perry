//! `perry_host_symbol_is_persistent_v1`: a process-lifetime Symbol (the
//! immortal symbol space) answers 1; a fresh `Symbol()`, a pointer-shaped word
//! no symbol owns and a non-pointer value answer 0.
use super::*;

fn description(text: &str) -> f64 {
    let s = crate::string::js_string_from_bytes(text.as_ptr(), text.len() as u32);
    crate::value::js_nanbox_string(s as i64)
}

#[test]
fn persistent_symbols_are_the_process_lifetime_ones() {
    let well_known = js_symbol_well_known_iterator().to_bits();
    assert_eq!(perry_host_symbol_is_persistent_v1(well_known), 1);
    let registered = unsafe { js_symbol_for(description("rthost.persistent")) }.to_bits();
    assert_eq!(perry_host_symbol_is_persistent_v1(registered), 1);
    let fresh = unsafe { js_symbol_new(description("rthost.fresh")) }.to_bits();
    assert_eq!(perry_host_symbol_is_persistent_v1(fresh), 0);
    assert_eq!(
        perry_host_symbol_is_persistent_v1(crate::value::POINTER_TAG | 0x1234_5678_9abc),
        0
    );
    assert_eq!(
        perry_host_symbol_is_persistent_v1(crate::value::TAG_NULL),
        0
    );
    assert_eq!(perry_host_symbol_is_persistent_v1(1.5f64.to_bits()), 0);
}
