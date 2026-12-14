//! Object.prototype.toString reads @@toStringTag before a built-in brand.

#[test]
fn a_map_with_its_own_to_string_tag_answers_with_it() {
    crate::gc::initialize_runtime_fixture();
    let _no_gc = crate::gc::GcSuppressScope::new();
    unsafe {
        let map = crate::value::js_nanbox_pointer(crate::map::js_map_alloc(0) as i64);
        let tag =
            crate::value::js_nanbox_pointer(crate::symbol::well_known_symbol("toStringTag") as i64);
        let mine = crate::value::js_nanbox_string(crate::string::js_string_from_bytes(
            b"Mine".as_ptr(),
            4,
        ) as i64);
        crate::symbol::js_object_set_symbol_property(map, tag, mine);
        let text = super::js_object_to_string(map);
        assert_eq!(
            crate::string::with_string_value_bytes(text, |b| b.to_vec()).as_deref(),
            Some(&b"[object Mine]"[..])
        );
    }
}
