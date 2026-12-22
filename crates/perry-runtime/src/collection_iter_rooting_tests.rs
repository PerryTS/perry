//! `new Map(iterable)` and its three siblings run user code per step: the
//! entry's "0" / "1" getters and the collection's own `set` / `add`. Each test
//! runs a moving minor inside that code and poisons the from-space, so a value
//! the constructor did not read back from a root is no object any more.
use crate::closure::{ClosureHeader, JsThis};
use crate::gc::{RuntimeHandle, RuntimeHandleScope};
use std::cell::Cell;

thread_local! {
    /// The `id` of the receiver `return()` was called on; -1 = never called.
    static CLOSED_ID: Cell<f64> = const { Cell::new(-1.0) };
    /// The `id`s the adder was called with: receiver-independent key and value.
    static ADDED: Cell<(f64, f64)> = const { Cell::new((-1.0, -1.0)) };
    static ADDER_CALLS: Cell<usize> = const { Cell::new(0) };
}

const ITERATOR_ID: f64 = 42.0;
const THROWN_ID: f64 = 7.0;
const KEY_ID: f64 = 3.0;
const VALUE_ID: f64 = 4.0;

struct MovingGc {
    _nursery: crate::gc::CopyingNurseryTestGuard,
    _triggers: crate::gc::GcTriggerThresholdTestGuard,
    _evacuate: crate::gc::knob_overrides::ForcedEvacuationTestGuard,
    _poison: crate::arena::ProtectionModeGuard,
}

fn moving_gc() -> MovingGc {
    let guards = MovingGc {
        _nursery: crate::gc::CopyingNurseryTestGuard::new(0),
        _triggers: crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers(),
        _evacuate: crate::gc::knob_overrides::ForcedEvacuationTestGuard::on(),
        _poison: crate::arena::ProtectionModeGuard::set(
            crate::arena::FromSpaceProtection::PoisonOnly,
        ),
    };
    crate::gc::register_runtime_handle_root_scanner_for_tests();
    crate::gc::gc_register_mutable_root_scanner(crate::object::shapes::scan_shape_table_rekey_mut);
    crate::gc::gc_register_mutable_root_scanner(crate::object::scan_shape_cache_roots_mut);
    CLOSED_ID.with(|id| id.set(-1.0));
    ADDED.with(|ids| ids.set((-1.0, -1.0)));
    ADDER_CALLS.with(|calls| calls.set(0));
    guards
}

fn undefined() -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

fn boxed<T>(ptr: *const T) -> f64 {
    crate::value::js_nanbox_pointer(ptr as i64)
}

fn name(text: &str) -> *mut crate::string::StringHeader {
    crate::string::js_string_from_bytes(text.as_ptr(), text.len() as u32)
}

fn get(object: f64, key: &str) -> f64 {
    let scope = RuntimeHandleScope::new();
    let object = scope.root_nanbox_f64(object);
    let key = name(key);
    let object = crate::value::js_nanbox_get_pointer(object.get_nanbox_f64()) as *const _;
    f64::from_bits(crate::object::js_object_get_field_by_name(object, key).bits())
}

fn set(object: &RuntimeHandle<'_>, key: &str, value: &RuntimeHandle<'_>) {
    let key = name(key);
    crate::object::js_object_set_field_by_name(
        crate::value::js_nanbox_get_pointer(object.get_nanbox_f64()) as *mut _,
        key,
        value.get_nanbox_f64(),
    );
}

/// A fresh young `{ id }`.
fn with_id(scope: &RuntimeHandleScope, id: f64) -> RuntimeHandle<'_> {
    let object = scope.root_nanbox_f64(boxed(crate::object::js_object_alloc(0, 1)));
    set(&object, "id", &scope.root_nanbox_f64(id));
    object
}

fn function<'s>(
    scope: &'s RuntimeHandleScope,
    info: *const crate::closure::JsFunctionInfo,
    capture: f64,
) -> RuntimeHandle<'s> {
    let capture = scope.root_nanbox_f64(capture);
    let closure = crate::closure::js_closure_alloc(info, 1);
    crate::closure::js_closure_set_capture_f64(closure, 0, capture.get_nanbox_f64());
    scope.root_nanbox_f64(boxed(closure))
}

/// Answers capture 0: `[Symbol.iterator]()` and `next()`.
extern "C" fn captured(closure: *const ClosureHeader, _this: JsThis) -> f64 {
    crate::closure::js_closure_get_capture_f64(closure, 0)
}

/// `return()`: which object is it called on?
extern "C" fn closing(_closure: *const ClosureHeader, this: JsThis) -> f64 {
    let id = get(this.as_f64(), "id");
    CLOSED_ID.with(|closed| closed.set(id));
    boxed(crate::object::js_object_alloc(0, 0))
}

/// `set(key, value)` / `add(value)`: the named collection point, then a throw.
extern "C-unwind" fn collecting_throwing_adder(
    closure: *const ClosureHeader,
    _this: JsThis,
    key: f64,
    value: f64,
) -> f64 {
    let scope = RuntimeHandleScope::new();
    let iterator = scope.root_nanbox_f64(crate::closure::js_closure_get_capture_f64(closure, 0));
    ADDER_CALLS.with(|calls| calls.set(calls.get() + 1));
    let (key, value) = (scope.root_nanbox_f64(key), scope.root_nanbox_f64(value));
    let id = |v: &RuntimeHandle<'_>| {
        if crate::value::js_nanbox_get_pointer(v.get_nanbox_f64()) == 0 {
            return -1.0;
        }
        get(v.get_nanbox_f64(), "id")
    };
    ADDED.with(|ids| ids.set((id(&key), id(&value))));
    crate::gc::gc_collect_minor();
    crate::exception::test_throw(with_id(&scope, THROWN_ID).get_nanbox_f64())
}

/// An entry getter: a collection, then a fresh `{ id: capture 0 }`.
extern "C" fn collecting_getter(closure: *const ClosureHeader, _this: JsThis) -> f64 {
    let id = crate::closure::js_closure_get_capture_f64(closure, 0);
    crate::gc::gc_collect_minor();
    let scope = RuntimeHandleScope::new();
    with_id(&scope, id).get_nanbox_f64()
}

/// What the iterator yields.
#[derive(Clone, Copy, PartialEq)]
enum Element {
    /// `{ id }`, an element of a set.
    Plain,
    /// `{ 0: { id }, 1: { id } }`.
    Entry,
    /// `{ get 0() {..}, get 1() {..} }`, both collecting.
    GetterEntry,
}

fn element(scope: &RuntimeHandleScope, kind: Element) -> RuntimeHandle<'_> {
    if kind == Element::Plain {
        return with_id(scope, KEY_ID);
    }
    let entry = scope.root_nanbox_f64(boxed(crate::object::js_object_alloc(0, 2)));
    for (key, id) in [("0", KEY_ID), ("1", VALUE_ID)] {
        if kind == Element::Entry {
            set(&entry, key, &with_id(scope, id));
            continue;
        }
        let getter = function(
            scope,
            crate::fn_info!(collecting_getter, 0; with_declared(0)),
            id,
        );
        let key = crate::value::js_nanbox_string(name(key) as i64);
        crate::object::js_object_define_accessor(
            entry.get_nanbox_f64(),
            key,
            getter.get_nanbox_f64(),
            undefined(),
        );
    }
    entry
}

/// Construct through `init`, whose collection inherits a collecting, throwing
/// `adder`, from an endless iterator over one entry. The iterator closed must
/// be the live one, and the value rethrown the one the adder threw.
fn check(kind: &str, adder: &str, make: fn() -> f64, init: fn(f64, f64) -> f64, yielded: Element) {
    let _gc = moving_gc();
    let scope = RuntimeHandleScope::new();

    let iterator = with_id(&scope, ITERATOR_ID);
    let element = element(&scope, yielded);
    let step = scope.root_nanbox_f64(boxed(crate::object::js_object_alloc(0, 2)));
    set(&step, "value", &element);
    let done = scope.root_nanbox_f64(f64::from_bits(crate::value::TAG_FALSE));
    set(&step, "done", &done);
    let answer = crate::fn_info!(captured, 0; with_declared(0));
    let next = function(&scope, answer, step.get_nanbox_f64());
    set(&iterator, "next", &next);
    let close = function(
        &scope,
        crate::fn_info!(closing, 0; with_declared(0)),
        undefined(),
    );
    set(&iterator, "return", &close);

    let iterable = scope.root_nanbox_f64(boxed(crate::object::js_object_alloc(0, 0)));
    let method = function(&scope, answer, iterator.get_nanbox_f64());
    unsafe {
        crate::symbol::js_object_set_symbol_property(
            iterable.get_nanbox_f64(),
            boxed(crate::symbol::well_known_symbol("iterator")),
            method.get_nanbox_f64(),
        );
    }

    let proto = scope.root_nanbox_f64(boxed(crate::object::js_object_alloc(0, 1)));
    let throwing = function(
        &scope,
        crate::fn_info!(unwind collecting_throwing_adder, 2; with_declared(2)),
        iterator.get_nanbox_f64(),
    );
    set(&proto, adder, &throwing);
    let collection = scope.root_nanbox_f64(make());
    crate::object::prototype_chain::object_set_user_prototype(
        crate::value::js_nanbox_get_pointer(collection.get_nanbox_f64()) as usize,
        proto.get_nanbox_f64().to_bits(),
    );

    // The first collection inside the constructor moves the young iterator: in
    // the adder for a plain entry, in the entry's "0" getter otherwise.
    let before = iterator.get_nanbox_f64().to_bits();
    let result = crate::exception::catch_js_throw(|| {
        init(collection.get_nanbox_f64(), iterable.get_nanbox_f64());
    });

    assert_eq!(ADDER_CALLS.with(Cell::get), 1, "{kind}: the adder ran once");
    assert_ne!(
        iterator.get_nanbox_f64().to_bits(),
        before,
        "{kind}: the iterator moved"
    );
    let (key, value) = ADDED.with(Cell::get);
    let thrown = result.expect_err("the adder's throw leaves the constructor");
    let mut stale = Vec::new();
    if CLOSED_ID.with(Cell::get) != ITERATOR_ID {
        stale.push("the iterator return() is called on");
    }
    if get(thrown, "id") != THROWN_ID {
        stale.push("the rethrown value");
    }
    if key != KEY_ID {
        stale.push("the key");
    }
    if yielded != Element::Plain && value != VALUE_ID {
        stale.push("the value");
    }
    assert!(stale.is_empty(), "{kind}: not read from a root: {stale:?}");
}

fn raw<T>(value: f64) -> *mut T {
    crate::value::js_nanbox_get_pointer(value) as *mut T
}

#[test]
fn map_constructor_closes_the_live_iterator_after_a_collecting_adder() {
    check(
        "Map",
        "set",
        || boxed(crate::map::js_map_alloc(4)),
        |map, iterable| boxed(crate::map::map_init_iterable(raw(map), iterable)),
        Element::Entry,
    );
}

#[test]
fn set_constructor_closes_the_live_iterator_after_a_collecting_adder() {
    check(
        "Set",
        "add",
        || boxed(crate::set::js_set_alloc(4)),
        |set, iterable| boxed(crate::set::set_init_iterable(raw(set), iterable)),
        Element::Plain,
    );
}

#[test]
fn weak_map_constructor_closes_the_live_iterator_after_a_collecting_adder() {
    check(
        "WeakMap",
        "set",
        || boxed(crate::weakref::js_weakmap_new()),
        |map, iterable| crate::weakref::js_weakmap_init_iterable(map, iterable),
        Element::Entry,
    );
}

#[test]
fn weak_set_constructor_closes_the_live_iterator_after_a_collecting_adder() {
    check(
        "WeakSet",
        "add",
        || boxed(crate::weakref::js_weakset_new()),
        |set, iterable| crate::weakref::js_weakset_init_iterable(set, iterable),
        Element::Plain,
    );
}

#[test]
fn map_constructor_reads_the_live_entry_and_key_after_a_collecting_getter() {
    check(
        "Map",
        "set",
        || boxed(crate::map::js_map_alloc(4)),
        |map, iterable| boxed(crate::map::map_init_iterable(raw(map), iterable)),
        Element::GetterEntry,
    );
}

#[test]
fn weak_map_constructor_reads_the_live_entry_and_key_after_a_collecting_getter() {
    check(
        "WeakMap",
        "set",
        || boxed(crate::weakref::js_weakmap_new()),
        |map, iterable| crate::weakref::js_weakmap_init_iterable(map, iterable),
        Element::GetterEntry,
    );
}
