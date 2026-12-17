//! `Readable.call(this)` for a server request, written as slots.
use super::*;
use crate::object::runtime_layouts::{
    emitter_slot, incoming_slot, readable_slot, INCOMING_MESSAGE,
};
use crate::object::slot_value::{Bool, SlotValue, Undef};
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
    if !crate::node_stream::state_record::ensure_record(this.get_nanbox_f64()) {
        return false;
    }
    init_readable_record(this.get_nanbox_f64());
    let state = scope.root_nanbox_f64(new_readable_state_view(this.get_nanbox_f64()));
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

/// The state record of a byte stream constructed without options, as
/// `init_lifecycle_state` and `init_readable_state` normalize it.
fn init_readable_record(stream: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let pipes = box_pointer(crate::array::js_array_alloc(0).cast());
    let (on, off) = (f64::from_bits(TAG_TRUE), f64::from_bits(TAG_FALSE));
    let null = f64::from_bits(TAG_NULL);
    // The sealed chain holds both as plain data: these reads collect nothing.
    let hook = |name| {
        builders::subclass_hook(stream.get_nanbox_f64(), name)
            .unwrap_or(f64::from_bits(TAG_UNDEFINED))
    };
    crate::node_stream::state_record::initialize_slots(
        stream.get_nanbox_f64(),
        &[
            (Slot::Destroyed, off),
            (Slot::Closed, off),
            (Slot::ReadableFlag, on),
            (Slot::ReadableLivePush, on),
            (Slot::ReadableAborted, off),
            (Slot::ReadableObjectMode, off),
            (Slot::ReadableFlowing, null),
            (Slot::Readable, on),
            (Slot::ReadableEnded, off),
            (Slot::EndEmitted, off),
            (Slot::Disturbed, off),
            (Slot::ReadableEncoding, null),
            (Slot::EmitClose, on),
            (Slot::AutoDestroy, on),
            (hidden_read_key(), hook(crate::runtime_state_key!(b"_read"))),
            (
                STREAM_DESTROY_KEY,
                hook(crate::runtime_state_key!(b"_destroy")),
            ),
        ],
        &[
            (StateData::ReadableBuffered, 0.0),
            (StateData::ReadableHwm, default_hwm(false)),
            (StateData::Pipes, pipes),
        ],
    );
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
}
