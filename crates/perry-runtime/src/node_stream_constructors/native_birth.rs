//! `Readable.call(this)` for a server request, written as slots.
use super::*;
use crate::object::runtime_layouts::{
    emitter_slot, incoming_slot, readable_slot, INCOMING_MESSAGE,
    INCOMING_MESSAGE_PROTOTYPE as proto,
};
use crate::object::slot_value::{Bool, LayoutKey, SlotValue, Undef};
use crate::object::ObjectHeader;

/// [`super::init_readable_native`] on a request just born on its
/// layout under the sealed, unwritten chain: that chain holds no program hook
/// and nothing that intercepts a key, and no options were passed, so every
/// value is known and each key is one store. Every allocation precedes the
/// first store. `false`, having changed no property, for any other receiver.
pub(crate) fn init_readable_in_slots(this: f64) -> bool {
    let receiver = crate::object::field_get_set::runtime_read_site::object_receiver;
    // SAFETY: `object_receiver` names a live object; the slots are its
    // layout's inline storage, and its word names that layout.
    let newborn = receiver(this).is_some_and(|obj| unsafe {
        let fields = (obj as *const u8).add(std::mem::size_of::<ObjectHeader>()) as *const u64;
        // A derived chain may carry a program's `_read` or `_destroy`.
        (*obj).parent_class_id == INCOMING_MESSAGE::WORD
            && [
                emitter_slot::EVENTS,
                emitter_slot::EVENTS_COUNT,
                emitter_slot::SHAPE_MODE,
                emitter_slot::MAX_LISTENERS,
                emitter_slot::CAPTURE,
                readable_slot::STATE,
                readable_slot::READ,
                readable_slot::DESTROY,
                readable_slot::CONSTRUCT,
                incoming_slot::SOCKET,
            ]
            .iter()
            .all(|&slot| *fields.add(slot as usize) == crate::value::TAG_HOLE)
            && instance_birth::on_layout_with_plain_chain(obj, INCOMING_MESSAGE::WORD)
    });
    if !newborn {
        return false;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(this);
    let events = scope.root_nanbox_f64(new_stream_events_object(StreamEvents::Readable));
    if !crate::node_stream::state_record::create_incoming_record(this.get_nanbox_f64()) {
        return false;
    }
    let pipes = scope.root_nanbox_f64(box_pointer(crate::array::js_array_alloc(0).cast()));
    let buffer = scope.root_nanbox_f64(box_pointer(crate::array::js_array_alloc(0).cast()));
    let hwm = default_hwm(false);
    // The exact chain proves both hooks are IncomingMessage.prototype's
    // ordinary methods (not FN_BUILTIN). Reload the holder after allocation.
    let obj = receiver(this.get_nanbox_f64()).expect("a rooted request");
    let holder = JSValue::from_bits(unsafe { crate::object::shapes::object_prototype_word(obj) });
    let hook = |slot| unsafe {
        let value = crate::object::field_get_set::object_field_at_with_live(
            holder.as_pointer(),
            slot,
            proto::SLOT_COUNT as u32,
        );
        f64::from_bits(value.bits())
    };
    crate::node_stream::state_record::initialize_slots(
        this.get_nanbox_f64(),
        &[
            (hidden_read_key(), hook(proto::NP_ATOM_U_READ::SLOT)),
            (STREAM_DESTROY_KEY, hook(proto::NP_ATOM_U_DESTROY::SLOT)),
        ],
        &[
            (StateData::ReadableHwm, hwm),
            (StateData::Pipes, pipes.get_nanbox_f64()),
            (StateData::ReadableChunks, buffer.get_nanbox_f64()),
        ],
    );
    let state = new_readable_state_view(&scope, &this, hwm, &pipes, &buffer);
    let obj = receiver(this.get_nanbox_f64()).expect("a rooted request");
    for (slot, value) in [
        (emitter_slot::EVENTS, events.get_nanbox_f64()),
        (readable_slot::STATE, state.get_nanbox_f64()),
        (emitter_slot::SHAPE_MODE, Bool(true).bits()),
        (emitter_slot::MAX_LISTENERS, Undef.bits()),
    ] {
        // SAFETY: live, on its layout, stored in the layout's key order.
        unsafe {
            crate::object::store_object_field_slot(obj, slot as usize, value.to_bits());
        }
    }
    // Reading the live `EventEmitter.prototype` can run a program getter.
    init_event_emitter_capture(this.get_nanbox_f64(), f64::from_bits(TAG_UNDEFINED));
    true
}

/// May the row of the classic stream methods that `key` (a STRING-tagged
/// property atom) names take a call of it on `value`? The value is a stream on
/// which no own property and no prototype in front of the stream's own defines
/// the name.
///
/// # Safety
/// `value` is a live value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_node_stream_is_own_instance(value: f64, key: u64) -> i32 {
    use crate::object::layout_probe::native_row;
    use crate::object::runtime_layouts as rl;
    let own = matches!(
        native_row::shape_word(value),
        rl::PASSTHROUGH::WORD
            | rl::TRANSFORM::WORD
            | rl::DUPLEX::WORD
            | rl::READABLE::WORD
            | rl::WRITABLE::WORD
    ) || native_row::reaches_native(value, key, |word| {
        matches!(
            word,
            rl::PASSTHROUGH_PROTOTYPE::WORD
                | rl::TRANSFORM_PROTOTYPE::WORD
                | rl::DUPLEX_PROTOTYPE::WORD
                | rl::READABLE_PROTOTYPE::WORD
                | rl::WRITABLE_PROTOTYPE::WORD
        )
    });
    own.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The slot birth leaves the request exactly as the general constructor
    /// does: the same scalar record words and slots, the same holes.
    #[test]
    fn a_slot_birth_is_the_constructors() {
        let _lock = crate::gc::global_side_table_test_lock();
        let _no_move = crate::gc::GcSuppressScope::new();
        let birth = || unsafe {
            crate::object::node_http_prototypes::js_node_http_incoming_message_create(
                f64::from_bits(TAG_UNDEFINED),
            )
        };
        let (fast, slow) = (birth(), birth());
        assert!(init_readable_in_slots(fast));
        assert!(
            !init_readable_in_slots(fast),
            "a constructed request declines"
        );
        init_readable_native(slow);
        crate::node_stream::mark_http_incoming(slow);
        // A pointer names each request's own cell.
        let scalar = |bits: u64| match JSValue::from_bits(bits).is_pointer() {
            true => None,
            false => Some(bits),
        };
        let record = |stream| {
            let words = crate::node_stream::state_record::test_record_slot_bits(stream);
            words.unwrap().into_iter().map(scalar).collect::<Vec<_>>()
        };
        assert_eq!(record(fast), record(slow));
        for slot in [hidden_read_key(), STREAM_DESTROY_KEY] {
            let hook =
                |request| crate::node_stream::state_record::read_slot(request, slot).unwrap();
            assert_eq!(hook(fast).to_bits(), hook(slow).to_bits(), "{slot:?}");
        }
        let state = crate::runtime_state_key!(b"_readableState").read_value(fast);
        let state = object_ptr_from_value(state).unwrap();
        for data in [
            StateData::ReadableChunks,
            StateData::Pipes,
            StateData::ReadableHwm,
        ] {
            let word = crate::node_stream::state_record::constructor_data(fast, data).unwrap();
            let field = crate::node_stream::state_view::read_birth_data(state, data).unwrap();
            assert_eq!(field.to_bits(), word.to_bits(), "{data:?}");
        }
        let existing = birth();
        assert!(crate::node_stream::state_record::ensure_record(existing));
        let before = record(existing);
        assert!(!init_readable_in_slots(existing));
        assert_eq!(record(existing), before);
        let slots = |stream| {
            let obj = object_ptr_from_value(stream).unwrap();
            let fields = unsafe { (obj as *const u8).add(std::mem::size_of::<ObjectHeader>()) };
            (0..INCOMING_MESSAGE::SLOT_COUNT)
                .map(|i| scalar(unsafe { *(fields as *const u64).add(i) }))
                .collect::<Vec<_>>()
        };
        assert_eq!(slots(fast), slots(slow));
        let names = |stream| {
            let names = crate::object::js_object_get_own_property_names(stream);
            let names = crate::value::js_nanbox_get_pointer(names) as *const crate::ArrayHeader;
            let joined = crate::array::js_array_join(names, std::ptr::null());
            crate::fs::validate::read_js_string_pub(f64::from_bits(
                JSValue::string_ptr(joined).bits(),
            ))
        };
        assert_eq!(names(fast), names(slow));
    }

    #[test]
    fn a_name_in_front_of_the_stream_prototype_leaves_its_native_row() {
        let _lock = crate::gc::global_side_table_test_lock();
        let _no_move = crate::gc::GcSuppressScope::new();
        let undefined = f64::from_bits(TAG_UNDEFINED);
        let atom = |name: &[u8]| unsafe {
            JSValue::string_ptr(crate::string::property_atom_from_bytes(name).cast_mut())
        };
        let own = |value, name| unsafe { js_node_stream_is_own_instance(value, atom(name).bits()) };
        let object = |value| object_ptr_from_value(value).unwrap() as *mut ObjectHeader;
        let set = |value, name| {
            let key = atom(name).as_string_ptr();
            crate::object::js_object_set_field_by_name(object(value), key, 1.0);
        };
        let stream = js_node_stream_passthrough_new(undefined);
        assert_eq!(own(stream, b"write"), 1);
        set(stream, b"added");
        assert_eq!((own(stream, b"write"), own(stream, b"added")), (1, 0));
        let front = box_pointer(crate::object::js_object_alloc(0, 0).cast());
        let native = crate::object::js_object_get_prototype_of(stream);
        crate::object::js_object_set_prototype_of(front, native);
        crate::object::js_object_set_prototype_of(stream, front);
        assert_eq!(own(stream, b"write"), 1);
        set(front, b"write");
        assert_eq!((own(stream, b"write"), own(stream, b"end")), (0, 1));
        for other in [undefined, 5.0] {
            assert_eq!(own(other, b"end"), 0);
        }
    }
}
