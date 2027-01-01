//! The core against a recording fake backend. Each test runs on its own
//! thread, so the thread-local core and ops start empty.

use super::*;
use perry_ffi::{ClosureHeader, JsThis, alloc_string};
use std::cell::RefCell;

/// The handle of the `n`th state created, from 1.
fn nth_state(n: usize) -> i64 {
    handle::of(n - 1)
}

thread_local! {
    static LOG: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static MODAL: Cell<bool> = const { Cell::new(false) };
}

fn log(entry: String) {
    LOG.with(|l| l.borrow_mut().push(entry));
}

fn take_log() -> Vec<String> {
    LOG.with(|l| std::mem::take(&mut *l.borrow_mut()))
}

const fn fake(textfield: TextfieldSync, defer_foreach: Option<fn() -> bool>) -> NativeOps {
    NativeOps {
        set_text: |h, t| log(format!("text {h} {t}")),
        set_slider_value: |h, v| log(format!("slider {h} {v}")),
        set_toggle: |h, on| log(format!("toggle {h} {on}")),
        set_textfield_text: |h, t| log(format!("field {h} {t}")),
        set_hidden: |h, hidden| log(format!("hidden {h} {hidden}")),
        clear_children: |h| log(format!("clear {h}")),
        add_child: |p, c| log(format!("add {p} {c}")),
        insert_child: |p, c, i| log(format!("insert {p} {c} {i}")),
        remove_child: |p, c| log(format!("remove {p} {c}")),
        closure_ptr: nanboxed_closure_ptr,
        child_handle: nanboxed_child_handle,
        defer_foreach,
        observe_textfield: None,
        textfield,
    }
}

static PLAIN: NativeOps = fake(
    TextfieldSync {
        suppress: false,
        after_callbacks: false,
    },
    None,
);
static SUPPRESSING: NativeOps = fake(
    TextfieldSync {
        suppress: true,
        after_callbacks: false,
    },
    None,
);
static LATE_FIELD: NativeOps = fake(
    TextfieldSync {
        suppress: false,
        after_callbacks: true,
    },
    None,
);
static DEFERRING: NativeOps = fake(
    TextfieldSync {
        suppress: false,
        after_callbacks: false,
    },
    Some(|| MODAL.with(Cell::get)),
);

const POINTER_TAG: u64 = 0x7FFD_0000_0000_0000;

fn boxed(ptr: *const ClosureHeader) -> f64 {
    f64::from_bits(POINTER_TAG | ptr as u64)
}

/// A render closure returning widget handle `100 + i`.
fn render_closure() -> f64 {
    unsafe extern "C" fn body(_: *const ClosureHeader, _: JsThis, i: f64) -> f64 {
        f64::from_bits(POINTER_TAG | (100 + i as u64))
    }
    boxed(perry_ffi::alloc_closure(
        perry_ffi::js_function_info!(body, 1),
        0,
    ))
}

fn string_ptr(text: &str) -> *const u8 {
    alloc_string(text).as_raw() as *const u8
}

fn setup(ops: &'static NativeOps) {
    register_ops(ops);
    take_log();
}

#[test]
fn state_set_updates_each_binding_kind() {
    setup(&PLAIN);
    let s = state_create(1.0);
    unsafe { bind_text_numeric(s, 10, string_ptr("n="), string_ptr("!")) };
    bind_slider(s, 11);
    bind_toggle(s, 12);
    bind_textfield(s, 13);
    take_log();
    state_set(s, 7.0);
    assert_eq!(
        take_log(),
        [
            "text 10 n=7!",
            "slider 11 7",
            "toggle 12 true",
            "field 13 7"
        ]
    );
    assert_eq!(state_get(s), 7.0);
    assert_eq!(state_get(99).to_bits(), UNDEFINED_BITS);
}

#[test]
fn text_template_reads_every_state() {
    setup(&PLAIN);
    let (a, b) = (state_create(1.0), state_create(2.0));
    let types = [0, 1, 0, 1];
    let values = [string_ptr("a=") as i64, a, string_ptr(" b=") as i64, b];
    unsafe { bind_text_template(20, 4, types.as_ptr(), values.as_ptr()) };
    state_set(a, 5.0);
    assert_eq!(take_log(), ["text 20 a=5 b=2"]);
    state_set(b, 6.0);
    assert_eq!(take_log(), ["text 20 a=5 b=6"]);
}

#[test]
fn visibility_shows_and_hides() {
    setup(&PLAIN);
    let s = state_create(1.0);
    bind_visibility(s, 30, 31);
    assert_eq!(take_log(), ["hidden 30 false", "hidden 31 true"]);
    state_set(s, 0.0);
    assert_eq!(take_log(), ["hidden 30 true", "hidden 31 false"]);
    let only_show = state_create(0.0);
    bind_visibility(only_show, 32, 0);
    assert_eq!(take_log(), ["hidden 32 true"]);
}

#[test]
fn for_each_clears_then_renders_in_order() {
    setup(&PLAIN);
    let s = state_create(2.0);
    for_each_init(40, s, render_closure());
    assert_eq!(take_log(), ["add 40 100", "add 40 101"]);
    state_set(s, 3.0);
    assert_eq!(
        take_log(),
        ["clear 40", "add 40 100", "add 40 101", "add 40 102"]
    );
    state_set(s, f64::NAN);
    assert_eq!(take_log(), ["clear 40"]);
    state_set(s, -4.0);
    assert_eq!(take_log(), ["clear 40"]);
}

#[test]
fn render_handler_coerces_count_and_skips_null() {
    setup(&PLAIN);
    foreach_render_handler(41, render_closure(), 2.0);
    assert_eq!(take_log(), ["clear 41", "add 41 100", "add 41 101"]);
    foreach_render_handler(41, render_closure(), f64::NAN);
    foreach_render_handler(41, render_closure(), -1.0);
    assert_eq!(take_log(), ["clear 41", "clear 41"]);
    foreach_render_handler(41, f64::from_bits(POINTER_TAG), 3.0);
    assert_eq!(take_log(), ["clear 41"]);
}

#[test]
fn on_change_callback_may_register_another() {
    unsafe extern "C" fn first(_: *const ClosureHeader, _: JsThis, _: f64) -> f64 {
        log("first".into());
        unsafe extern "C" fn second(_: *const ClosureHeader, _: JsThis, _: f64) -> f64 {
            log("second".into());
            0.0
        }
        let closure = perry_ffi::alloc_closure(perry_ffi::js_function_info!(second, 1), 0);
        state_on_change(nth_state(1), boxed(closure));
        0.0
    }
    setup(&PLAIN);
    let s = state_create(0.0);
    assert_eq!(s, nth_state(1));
    state_on_change(
        s,
        boxed(perry_ffi::alloc_closure(
            perry_ffi::js_function_info!(first, 1),
            0,
        )),
    );
    state_set(s, 1.0);
    assert_eq!(take_log(), ["first"]);
    state_set(s, 2.0);
    assert_eq!(take_log(), ["first", "second"]);
}

#[test]
fn suppressed_textfield_is_not_written_back() {
    setup(&SUPPRESSING);
    let s = state_create(0.0);
    let binding = bind_textfield(s, 50);
    assert_eq!(
        take_log(),
        ["field 50 0"],
        "a bound field shows the state's value"
    );
    assert!(textfield_binding(50).is_some_and(|b| Rc::ptr_eq(&b, &binding)));
    binding.suppress.set(true);
    state_set(s, 1.0);
    assert!(take_log().is_empty());
    binding.suppress.set(false);
    state_set(s, 2.0);
    assert_eq!(take_log(), ["field 50 2"]);
    assert!(!binding.suppress.get());
}

/// An observer that writes back turns a numeric state into text if it sees the first value.
#[test]
fn a_textfield_is_observed_after_it_shows_the_state() {
    static OBSERVING: NativeOps = NativeOps {
        observe_textfield: Some(|_, field| log(format!("observe {}", field.textfield_handle))),
        ..PLAIN
    };
    setup(&OBSERVING);
    let s = state_create(42.0);
    bind_textfield(s, 50);
    assert_eq!(take_log(), ["field 50 42", "observe 50"]);
    assert_eq!(state_get(s), 42.0);
}

#[test]
fn textfield_write_follows_the_backend_phase() {
    unsafe extern "C" fn callback(_: *const ClosureHeader, _: JsThis, _: f64) -> f64 {
        log("callback".into());
        0.0
    }
    for (ops, expected) in [
        (&PLAIN, ["field 60 1", "hidden 61 false", "callback"]),
        (&LATE_FIELD, ["hidden 61 false", "callback", "field 60 1"]),
    ] {
        setup(ops);
        let s = state_create(0.0);
        bind_textfield(s, 60);
        bind_visibility(s, 61, 0);
        state_on_change(
            s,
            boxed(perry_ffi::alloc_closure(
                perry_ffi::js_function_info!(callback, 1),
                0,
            )),
        );
        take_log();
        state_set(s, 1.0);
        assert_eq!(take_log(), expected);
    }
}

#[test]
fn modal_defers_for_each_rebuild_until_replayed() {
    setup(&DEFERRING);
    let s = state_create(1.0);
    for_each_init(70, s, render_closure());
    take_log();
    MODAL.with(|m| m.set(true));
    state_set(s, 2.0);
    state_set(s, 3.0);
    assert!(take_log().is_empty());
    assert!(has_deferred_rebuilds());
    MODAL.with(|m| m.set(false));
    replay_deferred_rebuilds();
    assert_eq!(
        take_log(),
        ["clear 70", "add 70 100", "add 70 101", "add 70 102"]
    );
    assert!(!has_deferred_rebuilds());
}

thread_local! {
    static SHARED: Cell<i64> = const { Cell::new(0) };
    static INNER: Cell<(i64, f64)> = const { Cell::new((0, 0.0)) };
}

unsafe extern "C" fn log_change(_: *const ClosureHeader, _: JsThis, _: f64) -> f64 {
    log("change".into());
    0.0
}

/// Each row binds a text widget and an `onChange` to the shared state.
fn row_with_bindings() -> f64 {
    unsafe extern "C" fn body(_: *const ClosureHeader, _: JsThis, i: f64) -> f64 {
        let shared = SHARED.with(Cell::get);
        unsafe { bind_text_numeric(shared, 300 + i as i64, string_ptr(""), string_ptr("")) };
        let change = perry_ffi::alloc_closure(perry_ffi::js_function_info!(log_change, 1), 0);
        state_on_change(shared, boxed(change));
        f64::from_bits(POINTER_TAG | (100 + i as u64))
    }
    boxed(perry_ffi::alloc_closure(
        perry_ffi::js_function_info!(body, 1),
        0,
    ))
}

#[test]
fn rerendered_rows_release_their_bindings() {
    setup(&PLAIN);
    let (count, shared) = (state_create(2.0), state_create(0.0));
    SHARED.with(|s| s.set(shared));
    for_each_init(80, count, row_with_bindings());
    for n in [3.0, 2.0, 2.0] {
        state_set(count, n);
    }
    take_log();
    state_set(shared, 9.0);
    assert_eq!(take_log(), ["text 300 9", "text 301 9", "change", "change"]);
}

#[test]
fn render_handler_rows_release_their_bindings() {
    setup(&PLAIN);
    let shared = state_create(0.0);
    SHARED.with(|s| s.set(shared));
    let closure = row_with_bindings();
    for n in [2.0, 3.0, 2.0] {
        foreach_render_handler(81, closure, n);
    }
    take_log();
    state_set(shared, 4.0);
    assert_eq!(take_log(), ["text 300 4", "text 301 4", "change", "change"]);
}

#[test]
fn nested_for_each_keeps_one_registration_per_live_host() {
    unsafe extern "C" fn outer_row(_: *const ClosureHeader, _: JsThis, i: f64) -> f64 {
        let (state, closure) = INNER.with(Cell::get);
        for_each_init(500 + i as i64, state, closure);
        f64::from_bits(POINTER_TAG | (400 + i as u64))
    }
    setup(&PLAIN);
    let (outer, inner) = (state_create(2.0), state_create(1.0));
    INNER.with(|c| c.set((inner, render_closure())));
    let outer_closure = boxed(perry_ffi::alloc_closure(
        perry_ffi::js_function_info!(outer_row, 1),
        0,
    ));
    for_each_init(82, outer, outer_closure);
    for _ in 0..4 {
        state_set(outer, 2.0);
    }
    take_log();
    state_set(inner, 1.0);
    assert_eq!(
        take_log(),
        ["clear 500", "add 500 100", "clear 501", "add 501 100"]
    );
}

unsafe extern "C" {
    fn js_state_init(id: f64, initial: f64);
    fn js_state_set(id: f64, value: f64);
    fn js_foreach_register(id: f64, container: i64, render: f64);
    fn js_register_foreach_render_handler(handler: extern "C" fn(i64, f64, f64));
}

fn string_value(text: &str) -> f64 {
    f64::from_bits(0x7FFF_0000_0000_0000 | string_ptr(text) as u64)
}

#[test]
fn nested_runtime_registrations_follow_their_rows() {
    extern "C" fn handler(container: i64, closure: f64, count: f64) {
        foreach_render_handler(container, closure, count);
    }
    unsafe extern "C" fn outer_row(_: *const ClosureHeader, _: JsThis, i: f64) -> f64 {
        let (_, closure) = INNER.with(Cell::get);
        unsafe { js_foreach_register(string_value("owners_inner"), 600 + i as i64, closure) };
        f64::from_bits(POINTER_TAG | (400 + i as u64))
    }
    setup(&PLAIN);
    unsafe { js_register_foreach_render_handler(handler) };
    INNER.with(|c| c.set((0, render_closure())));
    let outer_closure = boxed(perry_ffi::alloc_closure(
        perry_ffi::js_function_info!(outer_row, 1),
        0,
    ));
    unsafe {
        js_state_init(string_value("owners_outer"), 2.0);
        js_state_init(string_value("owners_inner"), 1.0);
        js_foreach_register(string_value("owners_outer"), 83, outer_closure);
        for _ in 0..4 {
            js_state_set(string_value("owners_outer"), 2.0);
        }
    }
    take_log();
    unsafe { js_state_set(string_value("owners_inner"), 1.0) };
    assert_eq!(
        take_log(),
        ["clear 600", "add 600 100", "clear 601", "add 601 100"]
    );
}

#[test]
fn top_level_bindings_survive_every_set() {
    setup(&PLAIN);
    let s = state_create(0.0);
    unsafe { bind_text_numeric(s, 10, string_ptr(""), string_ptr("")) };
    state_on_change(
        s,
        boxed(perry_ffi::alloc_closure(
            perry_ffi::js_function_info!(log_change, 1),
            0,
        )),
    );
    let rows = state_create(1.0);
    for_each_init(84, rows, render_closure());
    for n in 1..=5 {
        state_set(rows, f64::from(n));
        take_log();
        state_set(s, f64::from(n));
        assert_eq!(take_log(), [format!("text 10 {n}"), "change".to_string()]);
    }
}

thread_local! {
    static NEXT_HOST: Cell<i64> = const { Cell::new(0) };
}

unsafe extern "C" {
    fn js_eh_pad_enter(sp: *const u8, handle_height: u64);
}

/// An outer and an inner `ForEach` on one path-(b) state: the outer's
/// re-render disposes the inner hosts, and the dispatch must not paint them.
#[test]
fn runtime_dispatch_skips_hosts_disposed_by_an_earlier_handler_call() {
    extern "C" fn handler(container: i64, closure: f64, count: f64) {
        foreach_render_handler(container, closure, count);
    }
    unsafe extern "C" fn outer_row(_: *const ClosureHeader, _: JsThis, i: f64) -> f64 {
        let (_, closure) = INNER.with(Cell::get);
        let host = NEXT_HOST.with(|n| n.replace(n.get() + 1));
        unsafe { js_foreach_register(string_value("zombie_same"), host, closure) };
        f64::from_bits(POINTER_TAG | (400 + i as u64))
    }
    setup(&PLAIN);
    unsafe { js_register_foreach_render_handler(handler) };
    NEXT_HOST.with(|n| n.set(700));
    SHARED.with(|s| s.set(state_create(0.0)));
    INNER.with(|c| c.set((0, row_with_bindings())));
    let outer_closure = boxed(perry_ffi::alloc_closure(
        perry_ffi::js_function_info!(outer_row, 1),
        0,
    ));
    unsafe {
        js_state_init(string_value("zombie_same"), 2.0);
        js_foreach_register(string_value("zombie_same"), 85, outer_closure);
    }
    take_log();
    unsafe { js_state_set(string_value("zombie_same"), 2.0) };
    let log = take_log();
    assert!(
        !log.iter().any(|l| l == "clear 700" || l == "clear 701"),
        "dead hosts were painted: {log:?}"
    );
    take_log();
    state_set(SHARED.with(Cell::get), 1.0);
    let changes = take_log().iter().filter(|l| *l == "change").count();
    assert_eq!(changes, 4, "only the two live inner hosts keep their rows");
}

#[test]
fn deferred_rebuild_of_a_disposed_host_is_dropped() {
    unsafe extern "C" fn outer_row(_: *const ClosureHeader, _: JsThis, i: f64) -> f64 {
        let (state, closure) = INNER.with(Cell::get);
        let host = NEXT_HOST.with(|n| n.replace(n.get() + 1));
        for_each_init(host, state, closure);
        f64::from_bits(POINTER_TAG | (400 + i as u64))
    }
    setup(&DEFERRING);
    NEXT_HOST.with(|n| n.set(900));
    let (outer, inner) = (state_create(1.0), state_create(1.0));
    INNER.with(|c| c.set((inner, render_closure())));
    let outer_closure = boxed(perry_ffi::alloc_closure(
        perry_ffi::js_function_info!(outer_row, 1),
        0,
    ));
    for_each_init(86, outer, outer_closure);
    MODAL.with(|m| m.set(true));
    state_set(inner, 2.0);
    MODAL.with(|m| m.set(false));
    state_set(outer, 1.0);
    take_log();
    replay_deferred_rebuilds();
    assert_eq!(take_log(), Vec::<String>::new());
    assert!(!has_deferred_rebuilds());
}

#[test]
fn replay_skips_a_host_an_earlier_replay_disposed() {
    unsafe extern "C" fn outer_row(_: *const ClosureHeader, _: JsThis, i: f64) -> f64 {
        let (state, closure) = INNER.with(Cell::get);
        let host = NEXT_HOST.with(|n| n.replace(n.get() + 1));
        for_each_init(host, state, closure);
        f64::from_bits(POINTER_TAG | (400 + i as u64))
    }
    setup(&DEFERRING);
    NEXT_HOST.with(|n| n.set(950));
    let (outer, inner) = (state_create(1.0), state_create(1.0));
    INNER.with(|c| c.set((inner, render_closure())));
    let outer_closure = boxed(perry_ffi::alloc_closure(
        perry_ffi::js_function_info!(outer_row, 1),
        0,
    ));
    for_each_init(87, outer, outer_closure);
    MODAL.with(|m| m.set(true));
    state_set(outer, 1.0);
    state_set(inner, 2.0);
    MODAL.with(|m| m.set(false));
    take_log();
    replay_deferred_rebuilds();
    let log = take_log();
    assert!(!log.iter().any(|l| l == "clear 950"), "{log:?}");
}

/// Simulates a throw that skips a row's scope exit: the pad pops the entry of
/// the abandoned frame, so later top-level bindings do not attach to the row.
#[test]
fn owner_is_restored_when_a_throw_skips_the_scope_exit() {
    #[inline(never)]
    fn abandoned_row(row: owner::OwnerId) {
        owner::enter_for_test(row);
    }
    setup(&PLAIN);
    let s = state_create(0.0);
    let row = owner::create(None);
    abandoned_row(row);
    assert_eq!(owner::current(), Some(row));
    let here = 0u8;
    unsafe { js_eh_pad_enter(&here, 0) };
    assert_eq!(owner::current(), None);
    unsafe { bind_text_numeric(s, 10, string_ptr(""), string_ptr("")) };
    owner::dispose(row);
    take_log();
    state_set(s, 3.0);
    assert_eq!(take_log(), ["text 10 3"]);
}

#[test]
fn registration_without_a_value_still_dies_with_its_row() {
    extern "C" fn handler(container: i64, closure: f64, count: f64) {
        foreach_render_handler(container, closure, count);
    }
    setup(&PLAIN);
    unsafe { js_register_foreach_render_handler(handler) };
    let row = owner::create(None);
    owner::with_owner(row, || unsafe {
        js_foreach_register(string_value("late_value"), 960, render_closure());
    });
    owner::dispose(row);
    take_log();
    unsafe {
        js_state_init(string_value("late_value"), 2.0);
        js_state_set(string_value("late_value"), 3.0);
    }
    assert_eq!(take_log(), Vec::<String>::new());
}

#[test]
fn disposed_template_binding_leaves_no_index_entry() {
    setup(&PLAIN);
    let a = state_create(1.0);
    let row = owner::create(None);
    owner::with_owner(row, || {
        let types = [1];
        let values = [a];
        unsafe { bind_text_template(30, 1, types.as_ptr(), values.as_ptr()) };
    });
    assert!(with_core(|core| core.multi_text_index.contains_key(&a)));
    owner::dispose(row);
    assert!(with_core(|core| core.multi_text_index.is_empty()));
}

mod keyed_rows {
    use super::*;

    thread_local! {
        static RENDERS: Cell<u32> = const { Cell::new(0) };
        static ROW_CHANGE: Cell<bool> = const { Cell::new(false) };
        static THROW_KEY: Cell<i64> = const { Cell::new(-1) };
    }

    /// Items are numbers; the key is `floor(item / 10)`, so 10 -> 11 keeps
    /// the row. The row's widget is `100 + key`, its text is `300 + key`.
    fn key_closure() -> f64 {
        unsafe extern "C" fn body(_: *const ClosureHeader, _: JsThis, item: f64, _: f64) -> f64 {
            (item / 10.0).floor()
        }
        boxed(perry_ffi::alloc_closure(
            perry_ffi::js_function_info!(body, 2),
            0,
        ))
    }

    fn row_closure() -> f64 {
        unsafe extern "C" fn body(
            _: *const ClosureHeader,
            _: JsThis,
            item: f64,
            index: f64,
        ) -> f64 {
            RENDERS.with(|r| r.set(r.get() + 1));
            let (item_h, index_h) = (handle_id(item), handle_id(index));
            let key = (state_get(item_h) / 10.0).floor() as i64;
            if THROW_KEY.with(Cell::get) == key {
                unsafe { js_throw_program_value(7.0) };
            }
            unsafe { bind_text_numeric(item_h, 300 + key, string_ptr(""), string_ptr("")) };
            unsafe { bind_text_numeric(index_h, 400 + key, string_ptr("#"), string_ptr("")) };
            if ROW_CHANGE.with(Cell::get) {
                let change =
                    perry_ffi::alloc_closure(perry_ffi::js_function_info!(log_change, 1), 0);
                state_on_change(item_h, boxed(change));
            }
            f64::from_bits(POINTER_TAG | (100 + key as u64))
        }
        boxed(perry_ffi::alloc_closure(
            perry_ffi::js_function_info!(body, 2),
            0,
        ))
    }

    fn handle_id(value: f64) -> i64 {
        assert!(perry_ffi::JsValue::from_bits(value.to_bits()).is_handle());
        (value.to_bits() & 0x0000_FFFF_FFFF_FFFF) as i64
    }

    fn array(items: &[f64]) -> f64 {
        let mut arr = unsafe { perry_ffi::js_array_alloc(items.len() as u32) };
        for item in items {
            arr = unsafe {
                perry_ffi::js_array_push(arr, perry_ffi::JsValue::from_bits(item.to_bits()))
            };
        }
        boxed(arr as *const ClosureHeader)
    }

    fn start(items: &[f64]) -> (i64, i64) {
        setup(&PLAIN);
        RENDERS.with(|r| r.set(0));
        ROW_CHANGE.with(|c| c.set(false));
        THROW_KEY.with(|t| t.set(-1));
        let s = state_create(array(items));
        for_each_keyed_init(90, s, key_closure(), row_closure());
        (s, 90)
    }

    #[test]
    fn initial_paint_renders_each_row_once_in_order() {
        let (_, _) = start(&[10.0, 20.0, 30.0]);
        assert_eq!(
            take_log(),
            ["insert 90 101 0", "insert 90 102 1", "insert 90 103 2"]
        );
        assert_eq!(RENDERS.with(Cell::get), 3);
    }

    /// Reading the list runs the program where an element is a getter, and what
    /// it allocates can collect: the core must be free then for its own scan.
    #[test]
    fn a_list_with_getters_can_collect_while_it_is_read() {
        unsafe extern "C" {
            fn js_gc_collect();
            fn js_object_define_accessor(object: f64, key: f64, getter: f64, setter: f64) -> f64;
        }
        thread_local! {
            static READS: Cell<u32> = const { Cell::new(0) };
        }
        unsafe extern "C" fn item(_: *const ClosureHeader, _: JsThis) -> f64 {
            READS.with(|reads| reads.set(reads.get() + 1));
            unsafe { js_gc_collect() };
            f64::from(READS.with(Cell::get)) * 10.0
        }

        crate::ensure_gc_scanner_registered();
        let (s, _) = start(&[]);
        let list = array(&[0.0; 3]);
        for index in ["0", "1", "2"] {
            let key = f64::from_bits(0x7FFF_0000_0000_0000 | string_ptr(index) as u64);
            let getter = boxed(perry_ffi::alloc_closure(
                perry_ffi::js_function_info!(item, 0),
                0,
            ));
            let undefined = f64::from_bits(perry_ffi::JsValue::UNDEFINED.bits());
            unsafe { js_object_define_accessor(list, key, getter, undefined) };
        }
        take_log();
        state_set(s, list);
        assert_eq!(READS.with(Cell::get), 3);
        assert_eq!(
            take_log(),
            ["insert 90 101 0", "insert 90 102 1", "insert 90 103 2"]
        );
    }

    #[test]
    fn deleting_the_first_item_removes_one_view_and_renders_nothing() {
        let (s, _) = start(&[10.0, 20.0, 30.0]);
        take_log();
        state_set(s, array(&[20.0, 30.0]));
        assert_eq!(
            take_log(),
            ["remove 90 101", "text 402 #0", "text 403 #1"].map(String::from)
        );
        assert_eq!(RENDERS.with(Cell::get), 3);
    }

    #[test]
    fn reorder_keeps_widgets_and_moves_only_non_increasing_rows() {
        let (s, _) = start(&[10.0, 20.0, 30.0, 40.0]);
        take_log();
        state_set(s, array(&[10.0, 30.0, 20.0, 40.0]));
        let log = take_log();
        let structural: Vec<_> = log
            .iter()
            .filter(|l| l.starts_with("insert") || l.starts_with("remove"))
            .collect();
        assert_eq!(structural, ["insert 90 103 1"]);
        assert_eq!(RENDERS.with(Cell::get), 4);
    }

    #[test]
    fn changed_item_updates_the_row_without_rendering() {
        let (s, _) = start(&[10.0, 20.0]);
        take_log();
        state_set(s, array(&[10.0, 25.0]));
        assert_eq!(take_log(), ["text 302 25"]);
        assert_eq!(RENDERS.with(Cell::get), 2);
    }

    #[test]
    fn removed_rows_release_their_bindings_and_item_states() {
        let (s, _) = start(&[10.0, 20.0]);
        ROW_CHANGE.with(|c| c.set(true));
        state_set(s, array(&[10.0, 20.0, 30.0]));
        take_log();
        state_set(s, array(&[10.0]));
        take_log();
        state_set(nth_state(2), 11.0);
        assert_eq!(take_log(), ["text 301 11"]);
        assert_eq!(
            state_get(nth_state(6)).to_bits(),
            UNDEFINED_BITS,
            "disposed row's item is cleared"
        );
        assert_eq!(state_get(nth_state(4)).to_bits(), UNDEFINED_BITS);
        state_set(nth_state(6), 1.0);
        assert_eq!(
            take_log(),
            Vec::<String>::new(),
            "row 30's states have no bindings left"
        );
    }

    /// Items compare like `!==` except NaN: `-0` for `0` sets nothing.
    #[test]
    fn an_equal_item_sets_nothing() {
        let (s, _) = start(&[0.0, f64::NAN]);
        take_log();
        state_set(s, array(&[-0.0, f64::NAN]));
        assert_eq!(take_log(), Vec::<String>::new());
    }

    #[test]
    fn appending_renders_only_the_new_row() {
        let (s, _) = start(&[10.0]);
        take_log();
        state_set(s, array(&[10.0, 20.0]));
        assert_eq!(take_log(), ["insert 90 102 1"]);
        assert_eq!(RENDERS.with(Cell::get), 2);
    }

    #[test]
    fn non_array_value_is_an_empty_list() {
        let (s, _) = start(&[10.0]);
        take_log();
        state_set(s, 3.0);
        assert_eq!(take_log(), ["remove 90 101"]);
    }

    #[test]
    fn modal_defers_a_keyed_rebuild_until_replayed() {
        setup(&DEFERRING);
        RENDERS.with(|r| r.set(0));
        let s = state_create(array(&[10.0]));
        for_each_keyed_init(91, s, key_closure(), row_closure());
        take_log();
        MODAL.with(|m| m.set(true));
        state_set(s, array(&[10.0, 20.0]));
        assert!(take_log().is_empty());
        MODAL.with(|m| m.set(false));
        replay_deferred_rebuilds();
        assert_eq!(take_log(), ["insert 91 102 1"]);
    }

    unsafe extern "C-unwind" {
        fn js_throw_program_value(value: f64) -> !;
    }

    unsafe extern "C" {
        fn js_trap_call(
            body: unsafe extern "C-unwind" fn(*mut std::ffi::c_void),
            ctx: *mut std::ffi::c_void,
        ) -> i32;
        fn js_get_exception() -> f64;
        fn js_clear_exception();
    }

    /// A render that throws mid-pass propagates the throw, drops every row the
    /// pass held, and leaves the host able to reconcile again.
    #[test]
    fn a_throwing_render_propagates_and_the_host_recovers() {
        let (s, _) = start(&[10.0, 20.0, 30.0]);
        take_log();
        THROW_KEY.with(|t| t.set(4));
        struct Set(i64, f64);
        unsafe extern "C-unwind" fn body(raw: *mut std::ffi::c_void) {
            let set = unsafe { &*raw.cast::<Set>() };
            state_set(set.0, set.1);
        }
        let mut set = Set(s, array(&[10.0, 40.0, 20.0]));
        let threw = unsafe { js_trap_call(body, (&raw mut set).cast()) };
        assert_eq!(threw, 1);
        assert_eq!(unsafe { js_get_exception() }, 7.0);
        unsafe { js_clear_exception() };
        let mut removed: Vec<_> = take_log()
            .into_iter()
            .filter(|l| l.starts_with("remove"))
            .collect();
        removed.sort();
        assert_eq!(removed, ["remove 90 101", "remove 90 102", "remove 90 103"]);
        THROW_KEY.with(|t| t.set(-1));
        state_set(s, array(&[10.0, 20.0]));
        assert_eq!(take_log(), ["insert 90 101 0", "insert 90 102 1"]);
    }

    unsafe extern "C" {
        fn js_foreach_keyed_register(id: f64, container: i64, key: f64, render: f64);
        fn js_register_foreach_keyed_handler(handler: extern "C" fn(i64, f64, f64, f64));
    }

    /// A `ForEach` in the `App` body registers before `App` installs the
    /// handler: installing it paints the host, and installing it again does
    /// nothing more.
    #[test]
    fn installing_the_handler_paints_hosts_registered_before_it() {
        extern "C" fn absent(_: i64, _: f64, _: f64, _: f64) {}
        extern "C" fn handler(container: i64, key: f64, render: f64, items: f64) {
            foreach_keyed_handler(container, key, render, items);
        }
        setup(&PLAIN);
        RENDERS.with(|r| r.set(0));
        ROW_CHANGE.with(|c| c.set(false));
        THROW_KEY.with(|t| t.set(-1));
        unsafe {
            js_register_foreach_keyed_handler(absent);
            js_state_init(string_value("early_items"), array(&[10.0, 20.0]));
            js_foreach_keyed_register(
                string_value("early_items"),
                93,
                key_closure(),
                row_closure(),
            );
        }
        assert_eq!(take_log(), Vec::<String>::new());
        unsafe { js_register_foreach_keyed_handler(handler) };
        assert_eq!(take_log(), ["insert 93 101 0", "insert 93 102 1"]);
        unsafe { js_register_foreach_keyed_handler(handler) };
        assert_eq!(take_log(), Vec::<String>::new());
        assert_eq!(RENDERS.with(Cell::get), 2);
    }

    #[test]
    fn runtime_registration_paints_and_follows_state_sets() {
        extern "C" fn handler(container: i64, key: f64, render: f64, items: f64) {
            foreach_keyed_handler(container, key, render, items);
        }
        setup(&PLAIN);
        RENDERS.with(|r| r.set(0));
        ROW_CHANGE.with(|c| c.set(false));
        unsafe {
            js_register_foreach_keyed_handler(handler);
            js_state_init(string_value("keyed_items"), array(&[10.0, 20.0]));
            js_foreach_keyed_register(
                string_value("keyed_items"),
                92,
                key_closure(),
                row_closure(),
            );
        }
        assert_eq!(take_log(), ["insert 92 101 0", "insert 92 102 1"]);
        unsafe { js_state_set(string_value("keyed_items"), array(&[20.0])) };
        assert_eq!(take_log(), ["remove 92 101", "text 402 #0"]);
        assert_eq!(RENDERS.with(Cell::get), 2);
    }

    /// Replays the fake backend's insert/remove log onto `model`.
    fn children_from(log: &[String], model: &mut Vec<i64>) {
        for l in log {
            let p: Vec<&str> = l.split(' ').collect();
            match p[0] {
                "insert" => {
                    let w: i64 = p[2].parse().unwrap();
                    let i: usize = p[3].parse().unwrap();
                    model.retain(|x| *x != w);
                    assert!(i <= model.len(), "insert index {i} > len {}", model.len());
                    model.insert(i, w);
                }
                "remove" => {
                    let w: i64 = p[2].parse().unwrap();
                    model.retain(|x| *x != w);
                }
                _ => {}
            }
        }
    }

    /// 400 random subset/permutation transitions: the backend order matches
    /// the items and only new keys render.
    #[test]
    fn random_transitions_keep_backend_order_and_render_only_new_keys() {
        let mut seed: u64 = 0x1234_5678_9abc_def1;
        let mut rnd = move |n: u64| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) % n
        };
        let (s, _) = start(&[]);
        let mut model: Vec<i64> = Vec::new();
        let mut prev_keys: Vec<u64> = Vec::new();
        for _ in 0..400 {
            let mut pool: Vec<u64> = (0..9).collect();
            let n = rnd(10) as usize;
            let mut keys = Vec::new();
            while keys.len() < n.min(9) {
                let i = rnd(pool.len() as u64) as usize;
                keys.push(pool.swap_remove(i));
            }
            let items: Vec<f64> = keys.iter().map(|k| (k * 10 + rnd(10)) as f64).collect();
            let fresh = keys.iter().filter(|k| !prev_keys.contains(k)).count() as u32;
            RENDERS.with(|r| r.set(0));
            take_log();
            state_set(s, array(&items));
            children_from(&take_log(), &mut model);
            let want: Vec<i64> = keys.iter().map(|k| 100 + *k as i64).collect();
            assert_eq!(model, want, "from {prev_keys:?} to {keys:?}");
            assert_eq!(RENDERS.with(Cell::get), fresh);
            prev_keys = keys;
        }
    }

    thread_local! {
        static NEXT: Cell<f64> = const { Cell::new(0.0) };
        static TARGET: Cell<i64> = const { Cell::new(0) };
        static FIRED: Cell<u32> = const { Cell::new(0) };
        static MODE: Cell<u32> = const { Cell::new(0) };
    }
    /// onChange of a kept row's item: mode 1 re-enters `state_set` on the list,
    /// mode 2 throws.
    unsafe extern "C" fn chg(_: *const ClosureHeader, _: JsThis, _: f64) -> f64 {
        if FIRED.with(|f| {
            f.set(f.get() + 1);
            f.get()
        }) == 1
        {
            match MODE.with(Cell::get) {
                1 => state_set(TARGET.with(Cell::get), NEXT.with(Cell::get)),
                2 => unsafe { js_throw_program_value(9.0) },
                _ => {}
            }
        }
        0.0
    }

    /// A `set` of the list from inside its own reconcile applies afterwards.
    #[test]
    fn reentrant_set_from_a_row_on_change_applies_after_the_pass() {
        let (s, _) = start(&[10.0, 20.0, 30.0]);
        // State 1 is the list; each row then creates its item and index (2, 3 for the first).
        let change = perry_ffi::alloc_closure(perry_ffi::js_function_info!(chg, 1), 0);
        state_on_change(nth_state(2), boxed(change));
        MODE.with(|m| m.set(1));
        TARGET.with(|t| t.set(s));
        NEXT.with(|n| n.set(array(&[30.0, 15.0, 40.0])));
        FIRED.with(|f| f.set(0));
        let mut model = vec![101, 102, 103];
        take_log();
        state_set(s, array(&[10.0 + 1.0, 30.0, 20.0]));
        children_from(&take_log(), &mut model);
        assert_eq!(model, vec![103, 101, 104], "{model:?}");
    }

    /// Two hosts on one state: a `set` made while the first reconciles reaches
    /// the second, which must not then fall back to the older array.
    #[test]
    fn a_second_host_reconciles_with_the_latest_items() {
        let (s, _) = start(&[10.0, 20.0, 30.0]);
        for_each_keyed_init(91, s, key_closure(), row_closure());
        let change = perry_ffi::alloc_closure(perry_ffi::js_function_info!(chg, 1), 0);
        state_on_change(nth_state(2), boxed(change));
        MODE.with(|m| m.set(1));
        TARGET.with(|t| t.set(s));
        NEXT.with(|n| n.set(array(&[30.0, 15.0, 40.0])));
        FIRED.with(|f| f.set(0));
        let mut second = vec![101, 102, 103];
        take_log();
        state_set(s, array(&[11.0, 30.0, 20.0]));
        let log: Vec<String> = take_log()
            .into_iter()
            .filter(|l| l.contains(" 91 "))
            .collect();
        children_from(&log, &mut second);
        assert_eq!(second, vec![103, 101, 104], "{log:?}");
    }

    /// A throw from a kept row's onChange during the pass removes the rows,
    /// and the next `set` renders them afresh.
    #[test]
    fn throwing_row_on_change_removes_rows_and_the_next_set_recovers() {
        let (s, _) = start(&[10.0, 20.0, 30.0]);
        let change = perry_ffi::alloc_closure(perry_ffi::js_function_info!(chg, 1), 0);
        state_on_change(nth_state(2), boxed(change));
        MODE.with(|m| m.set(2));
        FIRED.with(|f| f.set(0));
        take_log();
        struct Set(i64, f64);
        unsafe extern "C-unwind" fn body(raw: *mut std::ffi::c_void) {
            let set = unsafe { &*raw.cast::<Set>() };
            state_set(set.0, set.1);
        }
        let mut set = Set(s, array(&[11.0, 30.0, 20.0]));
        let threw = unsafe { js_trap_call(body, (&raw mut set).cast()) };
        assert_eq!(threw, 1);
        unsafe { js_clear_exception() };
        let mut model = vec![101, 102, 103];
        children_from(&take_log(), &mut model);
        assert!(model.is_empty(), "rows left after throw: {model:?}");
        RENDERS.with(|r| r.set(0));
        state_set(s, array(&[10.0, 20.0, 30.0]));
        children_from(&take_log(), &mut model);
        assert_eq!(model, vec![101, 102, 103]);
        assert_eq!(RENDERS.with(Cell::get), 3);
    }
}

/// A state the compiler could not bind is read and written through the runtime's dispatch.
#[test]
fn an_unbound_state_is_reached_through_the_runtime() {
    unsafe extern "C" {
        fn js_native_call_method(
            receiver: f64,
            name: *const u8,
            name_len: usize,
            args: *const f64,
            args_len: usize,
        ) -> f64;
    }
    unsafe extern "C" fn next(_: *const ClosureHeader, _: JsThis, n: f64) -> f64 {
        n + 1.0
    }
    setup(&PLAIN);
    state_create(1.0);
    let s = state_create(2.0);
    let receiver = f64::from_bits(perry_ffi::JsValue::from_handle(s as u64).bits());
    let call = |name: &str, args: &[f64]| unsafe {
        js_native_call_method(
            receiver,
            name.as_ptr(),
            name.len(),
            args.as_ptr(),
            args.len(),
        )
    };
    call("set", &[3.0]);
    assert_eq!((call("get", &[]), state_get(nth_state(1))), (3.0, 1.0));
    state_set(
        s,
        boxed(perry_ffi::alloc_closure(
            perry_ffi::js_function_info!(next, 1),
            0,
        )),
    );
    assert_eq!(call("value", &[6.0]), 7.0);
}

#[test]
fn set_text_reaches_the_text_with_that_id() {
    setup(&PLAIN);
    let id = || string_ptr("text_ids_total");
    let value = || string_ptr("5");
    unsafe {
        set_text_by_id(id(), value());
        assert!(take_log().is_empty(), "no text has the id yet");
        name_text(901, id());
        name_text(902, std::ptr::null());
        set_text_by_id(id(), value());
        set_text_by_id(id(), std::ptr::null());
        set_text_by_id(std::ptr::null(), value());
    }
    assert_eq!(take_log(), ["text 901 5", "text 901 "]);
}
