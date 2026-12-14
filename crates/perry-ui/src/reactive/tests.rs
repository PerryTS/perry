//! The core against a recording fake backend. Each test runs on its own
//! thread, so the thread-local core and ops start empty.

use super::*;
use perry_ffi::{alloc_string, ClosureHeader, JsThis};
use std::cell::RefCell;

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
        closure_ptr: nanboxed_closure_ptr,
        child_handle: nanboxed_child_handle,
        defer_foreach,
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
        state_on_change(1, boxed(closure));
        0.0
    }
    setup(&PLAIN);
    let s = state_create(0.0);
    assert_eq!(s, 1);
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
    assert!(textfield_binding(50).is_some_and(|b| Rc::ptr_eq(&b, &binding)));
    binding.suppress.set(true);
    state_set(s, 1.0);
    assert!(take_log().is_empty());
    binding.suppress.set(false);
    state_set(s, 2.0);
    assert_eq!(take_log(), ["field 50 2"]);
    assert!(!binding.suppress.get());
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
