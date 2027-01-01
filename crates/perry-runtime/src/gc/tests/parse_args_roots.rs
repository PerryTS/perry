//! `util.parseArgs` holds each default and each non-string argument across
//! user getters. A descriptor getter that runs after they were read drops every
//! other reference to them and takes a young collection: only parseArgs' own
//! handles can keep the values its result carries. The sabotage twin leaves the
//! defaults unrooted and proves that the collection then frees them.

use super::super::*;
use super::support::*;

use crate::gc::RuntimeHandleScope;
use std::cell::Cell;

const DEFAULT_TEXT: &str = "a default long enough for the heap";
const ELEMENT_TEXT: &str = "a multiple default element on the heap";

/// Cell addresses the getter works on. Plain integers, not roots: the cells do
/// not move, and the config names the containers for the whole call.
#[derive(Clone, Copy, Default)]
struct Fixture {
    /// Option descriptors whose `default` the getter overwrites.
    a: usize,
    c: usize,
    /// The `args` array whose element the getter overwrites.
    args: usize,
    /// The watched values: `a`'s default, `c`'s array and its element, the
    /// non-string argument (complemented).
    default: usize,
    array: usize,
    element: usize,
    argument: usize,
}

/// What the collection inside the getter left alive.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Kept {
    /// The collection ran and freed a cell that nothing names.
    collected: bool,
    default: bool,
    array: bool,
    element: bool,
    argument: bool,
}

thread_local! {
    static FIXTURE: Cell<Fixture> = Cell::new(Fixture::default());
    static KEPT: Cell<Kept> = Cell::new(Kept::default());
    /// The getter's collection reads no stack word, and the getter throws.
    static BLIND: Cell<bool> = const { Cell::new(false) };
}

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

unsafe fn string_text(value: f64) -> String {
    crate::string::with_string_value_bytes(value, |b| String::from_utf8_lossy(b).into_owned())
        .expect("a string")
}

extern "C" fn inert_getter(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// `b.type`: drop the config's references to the watched values, then collect.
extern "C-unwind" fn collecting_type_getter(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let fixture = FIXTURE.with(Cell::get);
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    unsafe {
        let scope = RuntimeHandleScope::new();
        for descriptor in [fixture.a, fixture.c] {
            let descriptor = scope.root_nanbox_f64(f64::from_bits(ptr_bits(descriptor)));
            set(&descriptor, "default", undefined);
        }
        crate::array::js_array_set_f64(fixture.args as *mut _, 0, undefined);
    }
    let dead = young_leaf();
    #[cfg(not(target_arch = "wasm32"))]
    if BLIND.get() {
        crate::pheap::scan::test_blind_scan();
    }
    let before = gc_collection_count();
    let _ = gc_collect_minor();
    let alive = |addr| cell_generation(addr).is_some();
    KEPT.with(|kept| {
        kept.set(Kept {
            collected: gc_collection_count() > before && !alive(dead),
            default: alive(fixture.default),
            array: alive(fixture.array),
            element: alive(fixture.element),
            argument: alive(!fixture.argument),
        })
    });
    if BLIND.get() {
        crate::exception::test_throw(undefined);
    }
    string_value("boolean")
}

unsafe fn new_object(scope: &RuntimeHandleScope) -> crate::gc::RuntimeHandle<'_> {
    scope.root_nanbox_f64(object_value(crate::object::js_object_alloc_plain(0)))
}

/// `obj[name] = value`: the value rooted, the key born, then both re-read. The
/// handle on the value ends with the call.
unsafe fn set(obj: &crate::gc::RuntimeHandle<'_>, name: &str, value: f64) {
    let scope = RuntimeHandleScope::new();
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

/// `{ get [name]() {...} }`. An accessor makes the descriptor no plain data, so
/// parseArgs reads its fields by name and keeps none of them in field slots.
unsafe fn define_getter(
    obj: &crate::gc::RuntimeHandle<'_>,
    name: &str,
    getter: *mut crate::closure::ClosureHeader,
) {
    let scope = RuntimeHandleScope::new();
    let getter = scope.root_nanbox_f64(f64::from_bits(ptr_bits(getter as usize)));
    let bag = new_object(&scope);
    set(&bag, "get", getter.get_nanbox_f64());
    let key = scope.root_nanbox_f64(string_value(name));
    crate::object::js_object_define_property(
        obj.get_nanbox_f64(),
        key.get_nanbox_f64(),
        bag.get_nanbox_f64(),
    );
}

unsafe fn one_element_array(scope: &RuntimeHandleScope, value: f64) -> f64 {
    let array = scope.root_raw_mut_ptr(crate::array::js_array_alloc(0));
    array.set_raw_mut_ptr(crate::array::js_array_push_f64(
        array.get_raw_mut_ptr(),
        value,
    ));
    f64::from_bits(ptr_bits(array.get_raw_const_ptr::<u8>() as usize))
}

/// `{ args: [{}], allowPositionals: true, options: {
///      a: { type: "string", default: DEFAULT_TEXT, get note() {} },
///      c: { type: "string", multiple: true, default: [ELEMENT_TEXT], get note() {} },
///      b: { get type() { <drop the values, collect>; return "boolean" } } } }`
///
/// No handle of the fixture outlives the call; the caller roots the config.
unsafe fn collecting_config() -> f64 {
    let scope = RuntimeHandleScope::new();
    let scope = &scope;
    let yes = f64::from_bits(crate::value::TAG_TRUE);
    let note = || crate::closure::js_closure_alloc(crate::fn_info!(inert_getter, 0), 0);
    let mut fixture = Fixture::default();

    let a = new_object(scope);
    set(&a, "type", string_value("string"));
    let default = string_value(DEFAULT_TEXT);
    set(&a, "default", default);
    define_getter(&a, "note", note());
    fixture.a = addr_of(a.get_nanbox_f64());
    fixture.default = addr_of(default);

    let c = new_object(scope);
    set(&c, "type", string_value("string"));
    set(&c, "multiple", yes);
    let element = string_value(ELEMENT_TEXT);
    let array = one_element_array(scope, element);
    set(&c, "default", array);
    define_getter(&c, "note", note());
    fixture.c = addr_of(c.get_nanbox_f64());
    fixture.array = addr_of(array);
    fixture.element = addr_of(element);

    let b = new_object(scope);
    let getter =
        crate::closure::js_closure_alloc(crate::fn_info!(unwind collecting_type_getter, 0), 0);
    define_getter(&b, "type", getter);

    let options = new_object(scope);
    set(&options, "a", a.get_nanbox_f64());
    set(&options, "c", c.get_nanbox_f64());
    set(&options, "b", b.get_nanbox_f64());

    let argument = new_object(scope).get_nanbox_f64();
    let args = one_element_array(scope, argument);
    fixture.args = addr_of(args);
    fixture.argument = !addr_of(argument);

    let config = new_object(scope);
    set(&config, "args", args);
    set(&config, "allowPositionals", yes);
    set(&config, "options", options.get_nanbox_f64());
    FIXTURE.with(|f| f.set(fixture));
    config.get_nanbox_f64()
}

unsafe fn run(unrooted_defaults: bool) -> Kept {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let _scan = ConservativeScanDisabledGuard::new();
    register_runtime_handle_root_scanner_for_tests();
    KEPT.with(|kept| kept.set(Kept::default()));

    let config = collecting_config();
    crate::util_parse_args::sabotage::set_unrooted_defaults(unrooted_defaults);
    let result = crate::util_parse_args::js_util_parse_args(config);
    crate::util_parse_args::sabotage::set_unrooted_defaults(false);

    let kept = KEPT.with(Cell::get);
    if !unrooted_defaults {
        let fixture = FIXTURE.with(Cell::get);
        let values = get(result, "values");
        assert_eq!(addr_of(get(values, "a")), fixture.default);
        assert_eq!(string_text(get(values, "a")), DEFAULT_TEXT);
        assert_eq!(addr_of(get(values, "c")), fixture.array);
        let element = crate::array::js_array_get_f64(fixture.array as *const _, 0);
        assert_eq!(addr_of(element), fixture.element);
        assert_eq!(string_text(element), ELEMENT_TEXT);
        assert_eq!(get(values, "b").to_bits(), crate::value::TAG_UNDEFINED);
        let positionals = addr_of(get(result, "positionals"));
        assert_eq!(
            addr_of(crate::array::js_array_get_f64(positionals as *const _, 0)),
            !fixture.argument,
            "positionals[0] is the argument"
        );
    }
    kept
}

/// Red control for the argument: root `undefined` instead of the value in
/// `args_from_array` (`util_parse_args.rs`); the defaults have the twin below.
#[test]
fn parse_args_alone_keeps_its_values_across_a_collecting_getter() {
    assert_eq!(
        unsafe { run(false) },
        Kept {
            collected: true,
            default: true,
            array: true,
            element: true,
            argument: true,
        }
    );
}

/// The parsed arguments are a list on the Rust heap, which only a held list
/// makes a root: here the getter's collection reads no stack word and visits
/// no list of live handles. The getter then throws, because the frames above
/// it have lost their own handles.
///
/// Red control: `PERRY_HELD_WORD_SABOTAGE=skip` (held words are not read).
#[cfg(not(target_arch = "wasm32"))]
#[test]
fn parse_args_holds_its_parsed_arguments_in_a_list() {
    let _guard = CopyingNurseryTestGuard::new(0);
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_runtime_handle_root_scanner_for_tests();
    let config: crate::gc::HeldValues = std::iter::once(unsafe { collecting_config() }).collect();
    BLIND.set(true);
    let thrown =
        crate::exception::catch_thrown(|| crate::util_parse_args::js_util_parse_args(config[0]));
    assert!(thrown.is_err());
    assert_eq!(
        KEPT.get(),
        Kept {
            collected: true,
            default: true,
            array: true,
            element: true,
            argument: true,
        }
    );
}

#[test]
fn parse_args_defaults_die_in_the_getter_without_their_handles() {
    assert_eq!(
        unsafe { run(true) },
        Kept {
            collected: true,
            default: false,
            array: false,
            element: false,
            argument: true,
        },
        "the fixture or the runtime keeps a default alive some other way"
    );
}

/// The result is born on its declared layout; `tokens` is a hole unless asked for.
unsafe fn result_shape(tokens: bool) {
    let _trigger_guard = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let scope = RuntimeHandleScope::new();
    let args = scope.root_raw_mut_ptr(crate::array::js_array_alloc(0));
    let config = new_object(&scope);
    set(
        &config,
        "args",
        f64::from_bits(ptr_bits(args.get_raw_const_ptr::<u8>() as usize)),
    );
    if tokens {
        set(&config, "tokens", f64::from_bits(crate::value::TAG_TRUE));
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
