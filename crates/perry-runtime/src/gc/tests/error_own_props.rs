//! Node diagnostics and user-assigned properties are the Error's own
//! properties on `ObjectMeta.expando`, and follow ordinary heap tracing.

use super::super::*;
use super::support::*;

fn error_bits(err: usize) -> u64 {
    ptr_bits(err)
}

/// A registered Node diagnostic belongs to the Error, not to the address of
/// its movable message string. Force both cells through copied-minor so this
/// cannot pass when the collector happens to leave the message in place.
#[test]
fn test_error_code_survives_message_and_error_move() {
    let _guard = CopyingNurseryTestGuard::new(1);

    let message = crate::string::js_string_from_bytes(b"boom".as_ptr(), 4);
    crate::node_submodules::register_error_code_pub(message, "ERR_TEST_9530");
    crate::node_submodules::register_error_syscall(message, "open");
    crate::node_submodules::register_error_errno(message, -2);
    crate::node_submodules::register_error_path(message, "/missing/source".to_string());
    crate::node_submodules::register_error_dest(message, "/missing/dest".to_string());
    crate::node_submodules::register_error_hostname(message, "missing.test".to_string());
    let error = crate::error::js_error_new_with_message(message);
    let before_error = error as usize;
    let before_message = unsafe { (*error).message as usize };
    js_shadow_slot_set(0, error_bits(before_error));

    let _ = gc_collect_minor();

    let after_error = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    let after_message =
        unsafe { (*(after_error as *const crate::error::ErrorHeader)).message as usize };
    assert!(
        crate::gc::kept_in_place(after_error, before_error),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(
        crate::gc::kept_in_place(after_message, before_message),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    let moved_error = after_error as *const crate::error::ErrorHeader;
    assert_eq!(
        crate::node_submodules::error_code_for_error(moved_error).as_deref(),
        Some("ERR_TEST_9530"),
        "the moved error must retain its registered Node code"
    );
    let keys: Vec<String> = crate::node_submodules::error_user_props(after_error)
        .into_iter()
        .map(|(key, _)| key)
        .collect();
    assert_eq!(
        keys,
        ["errno", "code", "syscall", "path", "dest", "hostname"],
        "Node's uvException order"
    );
    assert_eq!(
        crate::node_submodules::error_user_prop(after_error, "errno"),
        Some(-2.0)
    );
    for (key, value) in [
        ("syscall", "open"),
        ("path", "/missing/source"),
        ("dest", "/missing/dest"),
        ("hostname", "missing.test"),
    ] {
        assert_eq!(
            crate::node_submodules::error_own_string(moved_error, key).as_deref(),
            Some(value)
        );
    }

    // Exercise the actual `err.code` property path, not only the table API.
    // Suppress new automatic collections after the explicit positive-control
    // move so the raw test pointer remains current while the getter allocates
    // its result string and the report materialises `.stack`.
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let code_key = crate::string::js_string_from_bytes(b"code".as_ptr(), 4);
    let code = crate::object::js_object_get_field_by_name(
        moved_error.cast::<crate::object::ObjectHeader>(),
        code_key,
    );
    unsafe { assert_string_bytes(code.as_string_ptr(), b"ERR_TEST_9530") };

    let report = unsafe { crate::exception::uncaught_native_error_report(moved_error.cast_mut()) };
    let (head, frames) = report
        .split_once('\n')
        .unwrap_or_else(|| panic!("the report must carry frames; got {report:?}"));
    assert_eq!(head, "Error [ERR_TEST_9530]: boom");
    assert!(
        frames.contains("    at "),
        "report lost its frames: {report:?}"
    );
}

/// A real ENOENT Error keeps its enumerable Node fields through relocation and
/// `util.inspect`, including the path that applications commonly log.
#[test]
fn test_moved_fs_enoent_round_trips_through_util_inspect() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let path = "/perry-9530-definitely-missing";
    let io_error = std::io::Error::from_raw_os_error(libc::ENOENT);
    let error = unsafe { crate::fs::build_fs_error_value(&io_error, "open", path) };
    let before_error = (error.to_bits() & POINTER_MASK) as usize;
    let before_message =
        unsafe { (*(before_error as *const crate::error::ErrorHeader)).message as usize };
    js_shadow_slot_set(0, error.to_bits());

    let _ = gc_collect_minor();

    let after_bits = js_shadow_slot_get(0);
    let after_error = (after_bits & POINTER_MASK) as usize;
    let after_message =
        unsafe { (*(after_error as *const crate::error::ErrorHeader)).message as usize };
    assert!(
        crate::gc::kept_in_place(after_error, before_error),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(
        crate::gc::kept_in_place(after_message, before_message),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );

    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    let inspected = crate::builtins::js_util_inspect(
        f64::from_bits(after_bits),
        f64::from_bits(crate::value::TAG_UNDEFINED),
    );
    let inspected = crate::value::JSValue::from_bits(inspected.to_bits());
    let text =
        unsafe { crate::symbol::str_from_header(inspected.as_string_ptr()).unwrap_or_default() };
    assert!(text.contains("code: 'ENOENT'"), "missing ENOENT: {text}");
    assert!(
        text.contains(if cfg!(windows) {
            r"\\perry-9530-definitely-missing'"
        } else {
            "path: '/perry-9530-definitely-missing'"
        }),
        "missing path: {text}"
    );
}

/// A rooted error that MOVES in a copied-minor must keep its user props —
/// the side-table entry is rekeyed to the new address by the move hook.
#[test]
fn test_error_user_props_survive_copied_minor_move() {
    let _guard = CopyingNurseryTestGuard::new(1);

    let err = crate::error::js_error_new() as usize;
    assert!(crate::arena::pointer_in_nursery(err));
    crate::node_submodules::diagnostics::set_error_user_prop(
        err,
        "code",
        f64::from_bits(crate::value::TAG_TRUE),
    );
    js_shadow_slot_set(0, error_bits(err));

    let twin = crate::error::js_error_new() as usize;
    crate::node_submodules::diagnostics::set_error_user_prop(
        twin,
        "code",
        f64::from_bits(crate::value::TAG_TRUE),
    );
    let _ = gc_collect_minor();

    let moved = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    assert!(
        crate::gc::kept_in_place(moved, err),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    let prop = crate::node_submodules::diagnostics::error_user_prop(moved, "code");
    assert_eq!(
        prop.map(f64::to_bits),
        Some(crate::value::TAG_TRUE),
        "user prop must be readable at the error's post-move address \
         (the side tables were keyed by the stale pre-move address)"
    );
    assert_eq!(
        cell_generation(twin),
        None,
        "the same collection frees an unrooted twin"
    );
    // The twin's cell is free memory now. The next error born in it must not
    // take over the property.
    let mut heir = crate::error::js_error_new() as usize;
    for _ in 0..200_000 {
        if heir == twin {
            break;
        }
        heir = crate::error::js_error_new() as usize;
    }
    assert_eq!(heir, twin, "premise: the dead error's cell is used again");
    assert!(
        crate::node_submodules::diagnostics::error_user_prop(heir, "code").is_none(),
        "an error born at a dead error's address must not inherit its props"
    );
}

/// An OBJECT-valued user prop must keep its referent alive across a
/// copied-minor and must read back at the referent's moved address.
#[test]
fn test_object_valued_user_prop_is_a_gc_root_and_rewrites() {
    let _guard = CopyingNurseryTestGuard::new(1);
    // #6759 phase 1: no scanner to re-register any more. The prop's referent
    // now hangs off the error's `ObjectMeta.expando` bag, so it is kept alive
    // and rewritten by ORDINARY object tracing rather than by a bespoke
    // mutable-root scanner over an address-keyed table. The guarantee this
    // test asserts is unchanged; the mechanism providing it is simpler.

    let err = crate::error::js_error_new() as usize;
    js_shadow_slot_set(0, error_bits(err));

    // The prop's object is reachable ONLY through the error's metadata bag.
    let cause = crate::object::js_object_alloc(0, 0);
    crate::node_submodules::diagnostics::set_error_user_prop(
        err,
        "cause",
        f64::from_bits(ptr_bits(cause as usize)),
    );

    let _ = gc_collect_minor();

    let moved_err = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    let prop = crate::node_submodules::diagnostics::error_user_prop(moved_err, "cause")
        .expect("prop must survive");
    let prop_addr = (prop.to_bits() & POINTER_MASK) as usize;
    assert!(
        crate::gc::kept_in_place(prop_addr, cause as usize),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    unsafe {
        let header = (prop_addr - crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
        assert_eq!(
            (*header).obj_type,
            crate::gc::GC_TYPE_OBJECT,
            "rewritten prop bits must point at the live moved object"
        );
    }
}

extern "C" fn moving_code_getter(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let _ = gc_collect_minor();
    let code = crate::string::js_string_from_bytes(b"ERR_TEST_REPORT".as_ptr(), 15);
    f64::from_bits(string_bits(code as usize))
}

/// The uncaught report reads the error's code, an own-property lookup that
/// can run user code and collect, before it reads the stack. A collection
/// there must leave the report materialising the stack of the live error.
#[test]
fn uncaught_report_survives_a_collection_in_the_code_lookup() {
    let _guard = CopyingNurseryTestGuard::new(1);
    let _triggers = GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    register_runtime_handle_root_scanner_for_tests();
    let scope = crate::gc::RuntimeHandleScope::new();

    let message = crate::string::js_string_from_bytes(b"boom".as_ptr(), 4);
    crate::node_submodules::register_error_code_pub(message, "ERR_TEST_REPORT");
    let error = crate::error::js_error_new_with_message(message) as usize;
    js_shadow_slot_set(0, error_bits(error));
    let getter = scope.root_nanbox_f64(f64::from_bits(ptr_bits(crate::closure::js_closure_alloc(
        crate::fn_info!(moving_code_getter, 0),
        0,
    ) as usize)));
    let descriptor = scope.root_nanbox_f64(f64::from_bits(ptr_bits(
        crate::object::js_object_alloc(0, 0) as usize,
    )));
    let get_key = crate::string::js_string_from_bytes(b"get".as_ptr(), 3);
    crate::object::js_object_set_field_by_name(
        (descriptor.get_nanbox_f64().to_bits() & POINTER_MASK) as *mut crate::object::ObjectHeader,
        get_key,
        getter.get_nanbox_f64(),
    );
    let code_key = crate::string::js_string_from_bytes(b"code".as_ptr(), 4);
    crate::object::js_object_define_property(
        f64::from_bits(js_shadow_slot_get(0)),
        f64::from_bits(string_bits(code_key as usize)),
        descriptor.get_nanbox_f64(),
    );

    let before = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    let report = unsafe {
        crate::exception::uncaught_native_error_report(before as *mut crate::error::ErrorHeader)
    };
    let after = (js_shadow_slot_get(0) & POINTER_MASK) as usize;
    assert!(
        crate::gc::kept_in_place(after, before),
        "page heap: the value must name the same cell after the call, and a collection must have reached it"
    );
    assert!(
        report.starts_with("Error [ERR_TEST_REPORT]: boom"),
        "report: {report:?}"
    );
    assert!(
        unsafe {
            !(*(after as *const crate::error::ErrorHeader))
                .stack
                .is_null()
        },
        "the stack was materialised on the error's pre-collection address"
    );
}
