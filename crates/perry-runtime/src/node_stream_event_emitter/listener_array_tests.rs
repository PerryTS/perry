use super::*;

#[test]
fn public_listener_registration_array_accessor_observations() {
    use crate::array::{js_array_alloc, js_array_get_f64, js_array_length, js_array_push_f64};
    use crate::object::node_http_prototypes as http;
    use std::cell::Cell;

    thread_local! {
        static GETS: Cell<u32> = const { Cell::new(0) };
        static SETS: Cell<u32> = const { Cell::new(0) };
    }
    extern "C" fn get_list(closure: *const ClosureHeader, _: crate::closure::JsThis) -> f64 {
        GETS.with(|count| count.set(count.get() + 1));
        crate::closure::js_closure_get_capture_f64(closure, 0)
    }
    extern "C" fn count_set(_: *const ClosureHeader, _: crate::closure::JsThis, _: f64) -> f64 {
        SETS.with(|count| count.set(count.get() + 1));
        f64::from_bits(TAG_UNDEFINED)
    }

    crate::gc::initialize_runtime_fixture();

    for method in [b"on".as_slice(), b"prependListener".as_slice()] {
        for full in [false, true] {
            let scope = crate::gc::RuntimeHandleScope::new();
            let undef = f64::from_bits(TAG_UNDEFINED);
            let req =
                scope.root_nanbox_f64(unsafe { http::js_node_http_incoming_message_create(undef) });
            unsafe { http::js_node_http_incoming_message_init(req.get_nanbox_f64(), undef) };
            let emitter = scope.root_nanbox_f64(js_event_emitter_object_new(undef));
            let callback = scope.root_nanbox_f64(box_pointer(
                js_closure_alloc(crate::fn_info!(noop_listener, 0), 0).cast(),
            ));
            let prior = scope.root_nanbox_f64(box_pointer(
                js_closure_alloc(crate::fn_info!(noop_listener, 0), 0).cast(),
            ));
            let array = scope.root_nanbox_f64(box_pointer(js_array_alloc(4).cast()));
            let ptr =
                || raw_ptr_from_value(array.get_nanbox_f64()) as *mut crate::array::ArrayHeader;
            let len = if full {
                unsafe { (*ptr()).capacity }
            } else {
                1
            };
            for _ in 0..len {
                let grown = js_array_push_f64(ptr(), prior.get_nanbox_f64());
                array.set_nanbox_f64(box_pointer(grown.cast()));
            }
            let getter = js_closure_alloc(crate::fn_info!(get_list, 0), 1);
            crate::closure::js_closure_set_capture_f64(getter, 0, array.get_nanbox_f64());
            let getter = scope.root_nanbox_f64(box_pointer(getter.cast()));
            let setter = scope.root_nanbox_f64(box_pointer(
                js_closure_alloc(crate::fn_info!(count_set, 1), 0).cast(),
            ));
            let key = scope.root_nanbox_f64(string_value("socket"));
            crate::object::js_object_define_accessor(
                req.get_nanbox_f64(),
                key.get_nanbox_f64(),
                getter.get_nanbox_f64(),
                setter.get_nanbox_f64(),
            );
            crate::runtime_state_key!(b"_events")
                .write_value(emitter.get_nanbox_f64(), req.get_nanbox_f64());
            let register = scope.root_nanbox_f64(bound_method(emitter.get_nanbox_f64(), method));
            GETS.with(|count| count.set(0));
            SETS.with(|count| count.set(0));
            unsafe {
                crate::closure::js_native_call_value(
                    register.get_nanbox_f64(),
                    crate::closure::plain_call_receiver(),
                    [key.get_nanbox_f64(), callback.get_nanbox_f64()].as_ptr(),
                    2,
                );
            }
            let index = if method == b"on" { len } else { 0 };
            assert_eq!(js_array_length(ptr()), len + 1);
            assert_eq!(
                js_array_get_f64(ptr(), index).to_bits(),
                callback.get_nanbox_u64()
            );
            assert_eq!(GETS.with(Cell::get), 1);
            assert_eq!(SETS.with(Cell::get), 0);
            if full {
                // Both the captured getter and this handle still name the
                // pre-growth array. Access through either must see the insert.
                let current = crate::value::resolve_forwarding(ptr() as usize);
                assert_ne!(current, ptr() as usize);
                let alias = crate::closure::js_closure_get_capture_f64(
                    raw_ptr_from_value(getter.get_nanbox_f64()) as *const ClosureHeader,
                    0,
                );
                let alias = raw_ptr_from_value(alias) as *const crate::array::ArrayHeader;
                assert_eq!(
                    js_array_get_f64(alias, index).to_bits(),
                    callback.get_nanbox_u64()
                );
            }
        }
    }
}

#[test]
fn active_emission_installs_a_copy_before_listener_insertion() {
    use crate::array::{js_array_get_f64, js_array_length, ArrayHeader};
    use crate::closure::{
        js_closure_get_capture_f64 as capture, js_closure_set_capture_f64 as save,
    };
    use std::cell::Cell;

    thread_local! {
        static GETS: Cell<u32> = const { Cell::new(0) };
        static SETS: Cell<u32> = const { Cell::new(0) };
        static LEN_AT_SET: Cell<u32> = const { Cell::new(0) };
        static LATER_CALLS: Cell<u32> = const { Cell::new(0) };
    }
    extern "C" fn register(c: *const ClosureHeader, _: crate::closure::JsThis) -> f64 {
        let args = [capture(c, 1), capture(c, 2)];
        unsafe {
            crate::closure::js_native_call_value(
                capture(c, 0),
                crate::closure::plain_call_receiver(),
                args.as_ptr(),
                2,
            )
        }
    }
    extern "C" fn later(_: *const ClosureHeader, _: crate::closure::JsThis) -> f64 {
        LATER_CALLS.with(|n| n.set(n.get() + 1));
        f64::from_bits(TAG_UNDEFINED)
    }
    extern "C" fn get(c: *const ClosureHeader, _: crate::closure::JsThis) -> f64 {
        GETS.with(|n| n.set(n.get() + 1));
        capture(c, 0)
    }
    extern "C" fn set(c: *const ClosureHeader, _: crate::closure::JsThis, copy: f64) -> f64 {
        SETS.with(|n| n.set(n.get() + 1));
        LEN_AT_SET.with(|n| {
            n.set(js_array_length(
                raw_ptr_from_value(copy) as *const ArrayHeader
            ))
        });
        save(
            raw_ptr_from_value(capture(c, 0)) as *mut ClosureHeader,
            0,
            copy,
        );
        f64::from_bits(TAG_UNDEFINED)
    }
    crate::gc::initialize_runtime_fixture();
    for method in [b"on".as_slice(), b"prependListener".as_slice()] {
        let scope = crate::gc::RuntimeHandleScope::new();
        let emitter =
            scope.root_nanbox_f64(js_event_emitter_object_new(f64::from_bits(TAG_UNDEFINED)));
        let key = scope.root_nanbox_f64(string_value("socket"));
        let add = scope.root_nanbox_f64(bound_method(emitter.get_nanbox_f64(), method));
        let next = scope.root_nanbox_f64(box_pointer(
            js_closure_alloc(crate::fn_info!(later, 0), 0).cast(),
        ));
        let reg = js_closure_alloc(crate::fn_info!(register, 0), 3);
        save(reg, 0, add.get_nanbox_f64());
        save(reg, 1, key.get_nanbox_f64());
        save(reg, 2, next.get_nanbox_f64());
        let reg = scope.root_nanbox_f64(box_pointer(reg.cast()));
        let second = scope.root_nanbox_f64(box_pointer(
            js_closure_alloc(crate::fn_info!(noop_listener, 0), 0).cast(),
        ));
        let on = scope.root_nanbox_f64(bound_method(emitter.get_nanbox_f64(), b"on"));
        for cb in [&reg, &second] {
            let args = [key.get_nanbox_f64(), cb.get_nanbox_f64()];
            unsafe {
                crate::closure::js_native_call_value(
                    on.get_nanbox_f64(),
                    crate::closure::plain_call_receiver(),
                    args.as_ptr(),
                    2,
                )
            };
        }
        let events = scope.root_nanbox_f64(
            crate::runtime_state_key!(b"_events").read_value(emitter.get_nanbox_f64()),
        );
        let original = scope.root_nanbox_f64(
            crate::runtime_state_key!(b"socket").read_value(events.get_nanbox_f64()),
        );
        let getter = js_closure_alloc(crate::fn_info!(get, 0), 1);
        save(getter, 0, original.get_nanbox_f64());
        let getter = scope.root_nanbox_f64(box_pointer(getter.cast()));
        let setter = js_closure_alloc(crate::fn_info!(set, 1), 1);
        save(setter, 0, getter.get_nanbox_f64());
        crate::object::js_object_define_accessor(
            events.get_nanbox_f64(),
            key.get_nanbox_f64(),
            getter.get_nanbox_f64(),
            box_pointer(setter.cast()),
        );
        GETS.with(|n| n.set(0));
        SETS.with(|n| n.set(0));
        assert_eq!(
            event_emitter::emit_stream_event(emitter.get_nanbox_f64(), key.get_nanbox_f64(), &[])
                .to_bits(),
            TAG_TRUE
        );
        assert_eq!((GETS.with(Cell::get), SETS.with(Cell::get)), (2, 1));
        assert_eq!(LEN_AT_SET.with(Cell::get), 2);
        assert_eq!(LATER_CALLS.with(Cell::get), 0);
        let installed = capture(
            raw_ptr_from_value(getter.get_nanbox_f64()) as *const ClosureHeader,
            0,
        );
        let original = raw_ptr_from_value(original.get_nanbox_f64()) as *const ArrayHeader;
        let copy = raw_ptr_from_value(installed) as *const ArrayHeader;
        assert_ne!(original, copy);
        assert_eq!(js_array_length(original), 2);
        assert_eq!(js_array_length(copy), 3);
        let expected = if method == b"on" {
            [&reg, &second, &next]
        } else {
            [&next, &reg, &second]
        };
        for (index, cb) in expected.iter().enumerate() {
            assert_eq!(
                js_array_get_f64(copy, index as u32).to_bits(),
                cb.get_nanbox_u64()
            );
        }
    }
}
