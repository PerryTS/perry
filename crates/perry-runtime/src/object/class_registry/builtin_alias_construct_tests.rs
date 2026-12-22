use super::*;

fn string(text: &str) -> f64 {
    crate::value::js_nanbox_string(crate::string::js_string_from_bytes(
        text.as_ptr(),
        text.len() as u32,
    ) as i64)
}

fn search_params_text(params: f64) -> String {
    let params = crate::value::js_nanbox_get_pointer(params) as *mut crate::ObjectHeader;
    let text = crate::url::search_params::js_url_search_params_to_string(params);
    crate::string::string_as_str(text).to_string()
}

/// `super(init)` of `class C extends URLSearchParams` constructs through this
/// arm, so it takes every init shape the direct constructor takes (#17159).
#[test]
fn url_search_params_takes_record_and_pairs_inits() {
    let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    crate::feature_hooks::install_url_values();

    let record = crate::object::js_object_alloc(0, 2);
    let a = crate::string::js_string_from_bytes(b"a".as_ptr(), 1);
    crate::object::js_object_set_field_by_name(record, a, string("1"));
    let b = crate::string::js_string_from_bytes(b"b".as_ptr(), 1);
    crate::object::js_object_set_field_by_name(record, b, string("2"));
    let record = crate::value::js_nanbox_pointer(record as i64);
    let params = construct(BuiltinConstructorIdentity::URLSearchParams, &[record]);
    assert_eq!(search_params_text(params), "a=1&b=2");

    let pair = crate::array::js_array_alloc(2);
    let pair = crate::array::js_array_push_f64(pair, string("k"));
    let pair = crate::array::js_array_push_f64(pair, string("v"));
    let pairs = crate::array::js_array_alloc(1);
    let pairs =
        crate::array::js_array_push_f64(pairs, crate::value::js_nanbox_pointer(pair as i64));
    let pairs = crate::value::js_nanbox_pointer(pairs as i64);
    let params = construct(BuiltinConstructorIdentity::URLSearchParams, &[pairs]);
    assert_eq!(search_params_text(params), "k=v");

    let params = construct(
        BuiltinConstructorIdentity::URLSearchParams,
        &[string("?x=1")],
    );
    assert_eq!(search_params_text(params), "x=1");
    let params = construct(BuiltinConstructorIdentity::URLSearchParams, &[]);
    assert_eq!(search_params_text(params), "");
}
