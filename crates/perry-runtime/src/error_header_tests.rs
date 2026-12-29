//! `ErrorHeader` layout regressions.
//!
//! Split out of `error.rs` to keep that file under the 2,000-line CI
//! cap (`scripts/check/check_file_size.sh`). Included from there with
//! `#[cfg(test)] #[path = "error_header_tests.rs"] mod header_unification_tests;`,
//! so `use super::*` still resolves against `error.rs`.

use super::*;

/// #6759 phase 1: an `ErrorHeader` owns a metadata edge, and it is
/// reachable through the SAME accessor an `ObjectHeader` is.
///
/// This is the gate the rest of the migration stands on: while "does this
/// cell own an ObjectMeta?" had no uniform answer, per-error state had
/// nowhere to live but a side table keyed by the error's address.
#[test]
fn error_cell_exposes_a_meta_edge_like_an_object() {
    let _lock = crate::gc::global_side_table_test_lock();
    unsafe {
        let msg = crate::string::js_string_from_bytes(b"boom".as_ptr(), 4);
        let err = js_error_new_with_message(msg);
        assert!(
            (*err).meta.is_null(),
            "a fresh error must start with no metadata record"
        );
        assert!(
            crate::object::cell_has_meta_edge(err as usize),
            "an error cell must be reachable through the uniform meta accessor"
        );
        let obj = crate::object::js_object_alloc(0, 0);
        assert!(
            crate::object::cell_has_meta_edge(obj as usize),
            "an object cell must answer the same accessor"
        );
        // A cell type that has NOT been unified yet must answer `None`
        // rather than mis-reading its own layout as a meta pointer.
        let arr = crate::array::js_array_alloc(0);
        assert!(
            !crate::object::cell_has_meta_edge(arr as usize),
            "a cell without a meta edge must report absence, not garbage"
        );
    }
}

/// #10956 (successor): an Error born in the slot a dead closure vacated must
/// not look like a function. With the magic word gone the question is the
/// closure's ShapeId word at +4 — an ErrorHeader's `error_kind` — and the
/// padding after `flags`, which `alloc_error` must scrub. Arena slots are
/// recycled without zeroing, so both are checked on a slot the test PROVES
/// was a dead closure's (a green run cannot mean "fresh zeroed memory").
#[cfg(target_pointer_width = "64")]
#[test]
fn an_error_born_in_a_dead_closure_slot_does_not_inherit_its_shape() {
    use crate::closure::js_closure_alloc;

    let _lock = crate::gc::global_side_table_test_lock();
    let _triggers = crate::gc::GcTriggerThresholdTestGuard::suppress_automatic_triggers();
    assert_eq!(
        crate::closure::closure_payload_size(6),
        std::mem::size_of::<ErrorHeader>(),
        "the fixture needs a closure the exact size of an ErrorHeader"
    );
    unsafe {
        // Whole pages of them: closures and errors take their cells from
        // different pages, and a page changes its use only when it is free.
        let dead: Vec<*mut u8> = (0..4096)
            .map(|_| js_closure_alloc(std::ptr::null(), 6) as *mut u8)
            .collect();
        // Nothing roots them: a full that reads no stack word frees them all.
        let cycles = crate::gc::testing::collections();
        crate::gc::testing::rooted_only(|| crate::gc::js_gc_collect());
        assert!(crate::gc::testing::collections() > cycles);
        assert!(
            dead.iter()
                .all(|&slot| crate::pheap::cell_of(slot as usize).is_none()),
            "premise: the full freed the dead closures"
        );
        // The heap hands a freed slot out again when its run comes round.
        let dead: std::collections::HashSet<*mut u8> = dead.into_iter().collect();
        let mut err = js_error_new();
        for _ in 0..200_000 {
            if dead.contains(&(err as *mut u8)) {
                break;
            }
            err = js_error_new();
        }

        assert!(
            dead.contains(&(err as *mut u8)),
            "the Error must reuse a dead closure's slot, or this test proves nothing"
        );
        let word = *((err as *const u8).add(crate::closure::CLOSURE_SHAPE_OFFSET) as *const u32);
        assert!(
            !crate::object::shapes::is_layout_word(word),
            "a recycled closure's ShapeId leaked into the Error's +4 word: {word:#x}"
        );
        assert!(!crate::closure::is_closure_ptr(err as usize));
        let pad = *((err as *const u8).add(12) as *const u32);
        assert_eq!(
            pad, 0,
            "the padding word must be scrubbed, not left as garbage"
        );
    }
}

/// A `[[Set]]` of an Error's builtin own `message` changes only its value
/// (ECMA-262 10.1.9.2 step 2.d.iv): it stays non-enumerable, as in Node,
/// while a key the program creates (`e.code = ..`) is enumerable.
#[test]
fn a_set_of_an_error_message_keeps_it_non_enumerable() {
    let _lock = crate::gc::global_side_table_test_lock();
    unsafe {
        let msg = crate::string::js_string_from_bytes(b"boom".as_ptr(), 4);
        let err = js_error_new_with_message(msg);
        let addr = err as usize;
        let kind = crate::object::exotic_expando::ExoticKind::Error;
        let value = crate::value::js_nanbox_pointer(err as i64);
        assert!(crate::object::exotic_expando::exotic_set_property(
            addr, kind, "message", 2.0, value
        ));
        assert!(crate::object::exotic_expando::exotic_set_property(
            addr, kind, "code", 3.0, value
        ));
        let keys = crate::object::exotic_expando::exotic_own_keys(kind, addr, true);
        assert_eq!(keys, vec![String::from("code")]);
        let attrs = crate::object::get_property_attrs(addr, "message").expect("message attributes");
        assert!(attrs.writable() && !attrs.enumerable() && attrs.configurable());
    }
}

/// The own keys of an Error are in [[OwnPropertyKeys]] order (ECMA-262
/// 10.1.11.1): array indices ascending, then the other strings, builtin ones
/// first. A copy takes the symbol keys too (7.3.25 CopyDataProperties).
#[test]
fn an_errors_keys_are_ordered_and_a_copy_takes_its_symbols() {
    let _lock = crate::gc::global_side_table_test_lock();
    unsafe {
        let _live = crate::gc::GcSuppressScope::new();
        let err = js_error_new_with_message(crate::string::js_string_from_bytes(b"m".as_ptr(), 1));
        let addr = err as usize;
        let kind = crate::object::exotic_expando::ExoticKind::Error;
        let value = crate::value::js_nanbox_pointer(err as i64);
        for key in ["b", "10", "2"] {
            assert!(crate::object::exotic_expando::exotic_set_property(
                addr, kind, key, 1.0, value
            ));
        }
        crate::symbol::js_object_set_symbol_property(
            value,
            crate::symbol::js_symbol_new_empty(),
            5.0,
        );
        let keys = crate::object::exotic_expando::exotic_own_keys(kind, addr, true);
        assert_eq!(keys, ["2", "10", "b"]);

        let names = crate::value::js_nanbox_get_pointer(
            crate::object::js_object_get_own_property_names(value),
        ) as *const crate::array::ArrayHeader;
        let names: Vec<String> = (0..crate::array::js_array_length(names))
            .map(|i| {
                let mut short = [0u8; crate::value::SHORT_STRING_MAX_LEN];
                let name = crate::array::js_array_get(names, i);
                let bytes = crate::string::js_string_key_bytes(name, &mut short).unwrap();
                String::from_utf8(bytes.to_vec()).unwrap()
            })
            .collect();
        assert_eq!(names, ["2", "10", "stack", "message", "b"]);

        let copy = crate::object::js_object_literal_spread(
            crate::value::js_nanbox_pointer(crate::object::js_object_alloc(0, 0) as i64),
            value,
        );
        let symbols = crate::symbol::js_object_get_own_property_symbols(copy);
        assert_eq!(
            crate::array::js_array_length(symbols as *const crate::array::ArrayHeader),
            1
        );

        // A getter takes the copy through the descriptor of each key.
        crate::object::descriptor_state::set_accessor_descriptor(
            addr,
            "g".to_string(),
            crate::object::descriptor_state::AccessorDescriptor { get: 0, set: 0 },
        );
        crate::object::js_object_literal_spread(
            crate::value::js_nanbox_pointer(crate::object::js_object_alloc(0, 0) as i64),
            value,
        );
        assert!((*err).stack.is_null(), "a copy does not format the trace");
    }
}

unsafe fn bag_of(err: *mut ErrorHeader) -> *mut crate::object::ObjectHeader {
    crate::object::cell_expando_get(err as usize).expect("the error has a property bag")
}

/// The bag an fs error is born with is the bag setting its keys one at a time
/// builds: the same kind, prototype and canonical key list (the two may still
/// be distinct shape records), and the same header flags. In particular it carries no
/// plain-object mark, which would let a miss on the bag answer for the error.
#[test]
fn an_fs_errors_born_bag_is_the_bag_its_keys_build() {
    let _lock = crate::gc::global_side_table_test_lock();
    unsafe {
        let _live = crate::gc::GcSuppressScope::new();
        let string = |s: &str| {
            let s = crate::string::js_string_from_bytes(s.as_ptr(), s.len() as u32);
            crate::value::js_nanbox_string(s as i64)
        };
        let born = js_error_new_with_message(crate::string::js_string_from_bytes(b"m".as_ptr(), 1));
        crate::io_error::attach_fs_error_props(born, "ENOENT", -2, "open", Some("/a"), Some("/b"));
        let grown =
            js_error_new_with_message(crate::string::js_string_from_bytes(b"m".as_ptr(), 1));
        for (key, value) in [
            ("errno", -2.0),
            ("code", string("ENOENT")),
            ("syscall", string("open")),
            ("path", string("/a")),
            ("dest", string("/b")),
        ] {
            crate::node_submodules::set_error_user_prop(grown as usize, key, value);
        }
        let (born, grown) = (bag_of(born), bag_of(grown));
        let layout = |bag: *mut crate::object::ObjectHeader| {
            let id = crate::object::shapes::object_shape_stamp(bag).0;
            let record = crate::object::shapes::shape_record_of_receiver(id).expect("a shape");
            let keys = crate::object::shapes::shape_descriptor_of_receiver(id)
                .expect("a descriptor")
                .keys_view();
            (
                record.object_kind(),
                record.proto_id(),
                keys.arr() as usize,
                keys.count(),
            )
        };
        assert_eq!(layout(born), layout(grown));
        let flags = |bag: *mut crate::object::ObjectHeader| {
            (*crate::gc::header_from_trusted_user_ptr(bag.cast()))._reserved
        };
        assert_eq!(flags(born), flags(grown));
        assert_eq!(flags(born) & crate::gc::OBJ_FLAG_PLAIN_ORDINARY, 0);

        // Born with the same key set: the same shape id, no new record per error.
        let shape_id = |bag: *mut crate::object::ObjectHeader| {
            crate::object::shapes::object_shape_stamp(bag).0
        };
        let born_again =
            js_error_new_with_message(crate::string::js_string_from_bytes(b"m".as_ptr(), 1));
        crate::io_error::attach_fs_error_props(
            born_again,
            "ENOENT",
            -2,
            "open",
            Some("/a"),
            Some("/b"),
        );
        assert_eq!(shape_id(bag_of(born_again)), shape_id(born));
        // Born with a different key set: a different shape id.
        let fewer =
            js_error_new_with_message(crate::string::js_string_from_bytes(b"m".as_ptr(), 1));
        crate::io_error::attach_fs_error_props(fewer, "ENOENT", -2, "open", Some("/a"), None);
        assert_ne!(shape_id(bag_of(fewer)), shape_id(born));
    }
}

/// An error that already has own properties keeps them, in their places, when
/// the fs properties are attached.
#[test]
fn attaching_fs_properties_keeps_the_ones_an_error_has() {
    let _lock = crate::gc::global_side_table_test_lock();
    unsafe {
        let _live = crate::gc::GcSuppressScope::new();
        let err = js_error_new_with_message(crate::string::js_string_from_bytes(b"m".as_ptr(), 1));
        crate::node_submodules::set_error_user_prop(err as usize, "extra", 1.0);
        crate::node_submodules::set_error_user_prop(err as usize, "errno", 5.0);
        let bag = bag_of(err);
        crate::io_error::attach_fs_error_props(err, "ENOENT", -2, "open", Some("/a"), None);
        assert_eq!(bag_of(err), bag, "the error keeps its bag");
        let props = crate::node_submodules::diagnostics::error_user_props(err as usize);
        let keys: Vec<&str> = props.iter().map(|(key, _)| key.as_str()).collect();
        assert_eq!(keys, ["extra", "errno", "code", "syscall", "path"]);
        assert_eq!((props[0].1, props[1].1), (1.0, -2.0));
    }
}
