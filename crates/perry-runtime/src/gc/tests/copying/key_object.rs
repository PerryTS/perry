//! An asymmetric `KeyObject` keeps its key when the collector moves it.

use super::*;

#[test]
fn a_moved_key_object_keeps_its_key() {
    let _guard = CopyingNurseryTestGuard::new(1);
    crate::object::native_module_registry::js_nm_install_crypto();
    let key = crate::key_object::new_key_object(crate::key_object::AsymmetricKey {
        text: zeroize::Zeroizing::new("text".to_owned()),
        private: true,
        asym_type: 12,
    })
    .to_bits();
    js_shadow_slot_set(0, key);

    collect_minor_trace(GcTriggerKind::Direct);

    let moved = f64::from_bits(js_shadow_slot_get(0));
    assert!(
        crate::gc::kept_in_place(moved.to_bits(), key),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    let held = crate::key_object::asymmetric_key(moved).unwrap();
    assert_eq!(held.text.as_str(), "text");
    assert!(held.private);
    assert_eq!(held.asym_type, 12);

    js_shadow_slot_set(0, crate::value::TAG_UNDEFINED);
}
