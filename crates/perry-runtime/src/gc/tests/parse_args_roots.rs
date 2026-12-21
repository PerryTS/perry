//! `util.parseArgs` holds the config, each option descriptor, each default
//! and each non-string argument across allocations and user getters. A
//! copying minor forced from a descriptor getter (after the earlier
//! descriptors' defaults were read, and after the arguments were read) must
//! leave every value the result carries at its live address. The sabotage
//! twin applies a default from the raw value read before the getter ran,
//! and proves the check sees a missed root.

use super::super::*;
use super::support::*;

use crate::gc::RuntimeHandleScope;

thread_local! {
    static GETTER_COPIED_OBJECTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

const DEFAULT_TEXT: &str = "a default long enough for the heap";
const ELEMENT_TEXT: &str = "a multiple default element on the heap";

fn object_value(obj: *mut crate::object::ObjectHeader) -> f64 {
    f64::from_bits(ptr_bits(obj as usize))
}

fn string_value(text: &str) -> f64 {
    let ptr = crate::string::js_string_from_bytes(text.as_ptr(), text.len() as u32);
    f64::from_bits(string_bits(ptr as usize))
}

fn addr_of(value: f64) -> usize {
    (value.to_bits() & POINTER_MASK) as usize
}

unsafe fn forwarded(value: f64) -> bool {
    let header =
        (addr_of(value) as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
    (*header).gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
}

unsafe fn string_text(value: f64) -> String {
    crate::string::with_string_value_bytes(value, |b| String::from_utf8_lossy(b).into_owned())
        .expect("a string")
}

extern "C" fn moving_type_getter(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let trace = collect_minor_trace(GcTriggerKind::Direct);
    GETTER_COPIED_OBJECTS.with(|c| c.set(c.get() + trace.copying_nursery.copied_objects));
    string_value("boolean")
}

unsafe fn new_object(scope: &RuntimeHandleScope) -> crate::gc::RuntimeHandle<'_> {
    scope.root_nanbox_f64(object_value(crate::object::js_object_alloc_plain(0)))
}

/// `obj[name] = value`: the value rooted, the key born, then both re-read.
unsafe fn set(
    scope: &RuntimeHandleScope,
    obj: &crate::gc::RuntimeHandle<'_>,
    name: &str,
    value: f64,
) {
    let value = scope.root_nanbox_f64(value);
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    crate::object::js_object_set_field_by_name(
        addr_of(obj.get_nanbox_f64()) as *mut crate::object::ObjectHeader,
        key,
        value.get_nanbox_f64(),
    );
}

unsafe fn get(obj: f64, name: &str) -> f64 {
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    crate::object::js_object_get_field_by_name_f64(
        addr_of(obj) as *const crate::object::ObjectHeader,
        key,
    )
}

/// `{ args: [arg], allowPositionals: true, options: {
///      a: { type: "string", default: DEFAULT_TEXT },
///      c: { type: "string", multiple: true, default: [ELEMENT_TEXT] },
///      b: { get type() { <moving minor>; return "boolean" } } } }`
unsafe fn moving_config(scope: &RuntimeHandleScope, arg: &crate::gc::RuntimeHandle<'_>) -> f64 {
    let a = new_object(scope);
    set(scope, &a, "type", string_value("string"));
    set(scope, &a, "default", string_value(DEFAULT_TEXT));

    let c = new_object(scope);
    set(scope, &c, "type", string_value("string"));
    set(
        scope,
        &c,
        "multiple",
        f64::from_bits(crate::value::TAG_TRUE),
    );
    let elements = scope.root_raw_mut_ptr(crate::array::js_array_alloc(0));
    let element = string_value(ELEMENT_TEXT);
    elements.set_raw_mut_ptr(crate::array::js_array_push_f64(
        elements.get_raw_mut_ptr(),
        element,
    ));
    set(
        scope,
        &c,
        "default",
        f64::from_bits(ptr_bits(elements.get_raw_const_ptr::<u8>() as usize)),
    );

    let b = new_object(scope);
    let getter = crate::closure::js_closure_alloc(crate::fn_info!(moving_type_getter, 0), 0);
    let getter = scope.root_nanbox_f64(f64::from_bits(ptr_bits(getter as usize)));
    let bag = new_object(scope);
    set(scope, &bag, "get", getter.get_nanbox_f64());
    let type_key = scope.root_nanbox_f64(string_value("type"));
    crate::object::js_object_define_property(
        b.get_nanbox_f64(),
        type_key.get_nanbox_f64(),
        bag.get_nanbox_f64(),
    );

    let options = new_object(scope);
    set(scope, &options, "a", a.get_nanbox_f64());
    set(scope, &options, "c", c.get_nanbox_f64());
    set(scope, &options, "b", b.get_nanbox_f64());

    let args = scope.root_raw_mut_ptr(crate::array::js_array_alloc(0));
    args.set_raw_mut_ptr(crate::array::js_array_push_f64(
        args.get_raw_mut_ptr(),
        arg.get_nanbox_f64(),
    ));

    let config = new_object(scope);
    set(
        scope,
        &config,
        "args",
        f64::from_bits(ptr_bits(args.get_raw_const_ptr::<u8>() as usize)),
    );
    set(
        scope,
        &config,
        "allowPositionals",
        f64::from_bits(crate::value::TAG_TRUE),
    );
    set(scope, &config, "options", options.get_nanbox_f64());
    config.get_nanbox_f64()
}

struct Outcome {
    copied: usize,
    default_stale: bool,
}

unsafe fn run(stale_default: bool) -> Outcome {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_runtime_handle_root_scanner_for_tests();
    GETTER_COPIED_OBJECTS.with(|c| c.set(0));

    let scope = RuntimeHandleScope::new();
    let arg = new_object(&scope);
    let config = moving_config(&scope, &arg);

    crate::util_parse_args::sabotage::set_stale_default(stale_default);
    let result = crate::util_parse_args::js_util_parse_args(config);
    crate::util_parse_args::sabotage::set_stale_default(false);
    let copied = GETTER_COPIED_OBJECTS.with(|c| c.get());

    assert!(
        !forwarded(result),
        "parseArgs returned a pre-collection address"
    );
    let values = get(result, "values");
    assert!(
        !forwarded(values),
        "result.values is a pre-collection address"
    );
    // A missed root leaves values.a at its pre-collection address: either the
    // forwarding header is still there, or the nursery was reset under it.
    let a = get(values, "a");
    let default_stale = forwarded(a)
        || crate::string::with_string_value_bytes(a, |b| b == DEFAULT_TEXT.as_bytes())
            != Some(true);
    if !stale_default {
        let c = get(values, "c");
        assert!(!forwarded(c), "values.c is a pre-collection address");
        let c = addr_of(c) as *const crate::array::ArrayHeader;
        assert_eq!((*c).length, 1);
        let element = crate::array::js_array_get_f64(c, 0);
        assert!(
            !forwarded(element),
            "values.c[0] is a pre-collection address"
        );
        assert_eq!(string_text(element), ELEMENT_TEXT);

        assert_eq!(get(values, "b").to_bits(), crate::value::TAG_UNDEFINED);
        let positionals = get(result, "positionals");
        assert!(!forwarded(positionals));
        let positional = crate::array::js_array_get_f64(
            addr_of(positionals) as *const crate::array::ArrayHeader,
            0,
        );
        assert!(
            !forwarded(positional),
            "positionals[0] is a pre-collection address"
        );
        assert_eq!(
            positional.to_bits(),
            arg.get_nanbox_f64().to_bits(),
            "positionals[0] is the argument"
        );
    }
    Outcome {
        copied,
        default_stale,
    }
}

#[test]
fn parse_args_values_survive_a_minor_inside_the_descriptor_walk() {
    let outcome = unsafe { run(false) };
    assert!(
        outcome.copied > 0,
        "the descriptor getter moved nothing -- the checks would be vacuous"
    );
    assert!(
        !outcome.default_stale,
        "values.a is a pre-collection address"
    );
}

/// Sabotage twin: the same run with the default held raw across the getter.
#[test]
fn parse_args_sabotage_unrooted_default_is_caught() {
    let outcome = unsafe { run(true) };
    assert!(outcome.copied > 0, "the descriptor getter moved nothing");
    assert!(
        outcome.default_stale,
        "an unrooted default was not caught: the test cannot see a missed root"
    );
}

/// The result is born on its declared layout; `tokens` is a hole unless asked for.
unsafe fn result_shape(tokens: bool) {
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let scope = RuntimeHandleScope::new();
    let args = scope.root_raw_mut_ptr(crate::array::js_array_alloc(0));
    let config = new_object(&scope);
    set(
        &scope,
        &config,
        "args",
        f64::from_bits(ptr_bits(args.get_raw_const_ptr::<u8>() as usize)),
    );
    if tokens {
        set(
            &scope,
            &config,
            "tokens",
            f64::from_bits(crate::value::TAG_TRUE),
        );
    }
    let result = scope.root_nanbox_f64(crate::util_parse_args::js_util_parse_args(
        config.get_nanbox_f64(),
    ));
    crate::gc::js_gc_collect();
    let obj = addr_of(result.get_nanbox_f64()) as *mut crate::object::ObjectHeader;
    assert_eq!(
        (*obj).parent_class_id,
        (*crate::object::runtime_layouts::PARSE_ARGS_RESULT::desc()).layout_id
    );
    let keys = crate::object::js_object_keys(obj);
    assert_eq!((*keys).length, if tokens { 3 } else { 2 });
    let key = crate::string::js_string_from_bytes(b"tokens".as_ptr(), 6);
    assert_eq!(crate::object::own_key_present(obj, key), tokens);
}

#[test]
fn parse_args_result_is_born_on_its_layout_without_tokens() {
    unsafe { result_shape(false) }
}

#[test]
fn parse_args_result_is_born_on_its_layout_with_tokens() {
    unsafe { result_shape(true) }
}
