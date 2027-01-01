//! node:stream readable/writable state, split from node_stream.rs for #1987.
use super::*;
use crate::closure::{js_closure_alloc, js_closure_set_capture_f64, js_closure_set_capture_ptr};
use crate::gc::RuntimeHandle;
#[cfg(test)]
use crate::object::js_object_get_field_by_name_f64;
use crate::object::{ObjectHeader, js_object_set_field_by_name};
use crate::value::JSValue;

#[path = "node_stream_readwrite/keys.rs"]
mod keys;
pub(super) use keys::hidden_key;
#[cfg(test)]
pub(crate) use keys::hidden_key_for_test;
pub(super) use keys::mark_disturbed;
pub(super) use keys::object_ptr_from_value;
pub(super) use keys::own_field_by_key_bytes;
pub(super) use keys::string_value_eq;

/// A helper object's private keys (`__perry…`: an async iterator's queue, a
/// state view's owner) are written only on the object they describe, never
/// on a prototype, so they are read as own properties: a missing private key
/// must not walk the prototype chain. Public names (`destroyed`, `autoDestroy`, …) keep ordinary [[Get]],
/// since a subclass or an options object may supply them by inheritance.
#[cfg(test)]
fn is_private_key(key: *const crate::string::StringHeader) -> bool {
    const PRIVATE: &[u8] = b"__perry";
    if key.is_null() {
        return false;
    }
    unsafe {
        let len = (*key).byte_len as usize;
        len >= PRIVATE.len()
            && std::slice::from_raw_parts(
                (key as *const u8).add(std::mem::size_of::<crate::string::StringHeader>()),
                PRIVATE.len(),
            ) == PRIVATE
    }
}

/// A key of a stream's runtime state: a [`Slot`] of its state record, or the
/// name of an ordinary property (`destroyed`, `readableEnded`, … which node
/// shows on the stream, and the private keys of non-stream helper objects
/// such as async iterators).
pub(super) trait StateKey: Copy {
    fn read(self, value: f64) -> Option<f64>;
    fn write(self, value: f64, field_value: f64);
}

/// Named writes may still define a key; only named reads require a site.
pub(super) trait StateKeyWrite: Copy {
    fn write(self, value: f64, field_value: f64);
}
impl<K: StateKey> StateKeyWrite for K {
    fn write(self, value: f64, field_value: f64) {
        StateKey::write(self, value, field_value);
    }
}
#[cfg(not(test))]
impl StateKeyWrite for *mut crate::string::StringHeader {
    fn write(self, value: f64, field_value: f64) {
        set_named_hidden_value(value, self, field_value);
    }
}

/// A public datum lives on its side's state object (`state_record.rs`).
impl StateKey for StateData {
    #[inline]
    fn read(self, value: f64) -> Option<f64> {
        read_state_data(value, self)
    }
    #[inline]
    fn write(self, value: f64, field_value: f64) {
        write_state_data(value, self, field_value)
    }
}

impl StateKey for Slot {
    #[inline]
    fn read(self, value: f64) -> Option<f64> {
        #[cfg(test)]
        if std::env::var_os("PERRY_TEST_STREAM_MODE_BY_NAME").is_some() {
            match self {
                Slot::ReadableObjectMode => {
                    return StateKey::read(hidden_key(b"readableObjectMode"), value);
                }
                Slot::WritableObjectMode => {
                    return StateKey::read(hidden_key(b"writableObjectMode"), value);
                }
                _ => {}
            }
        }
        read_slot(value, self)
    }
    #[inline]
    fn write(self, value: f64, field_value: f64) {
        write_slot(value, self, field_value)
    }
}

#[cfg(test)]
impl StateKey for *mut crate::string::StringHeader {
    fn read(self, value: f64) -> Option<f64> {
        let obj = object_ptr_from_value(value)?;
        let value = if is_private_key(self) {
            let own = unsafe { crate::object::own_data_field_by_name(obj, self) }?;
            f64::from_bits(own.bits())
        } else {
            js_object_get_field_by_name_f64(obj as *const ObjectHeader, self)
        };
        if value.to_bits() == TAG_UNDEFINED {
            None
        } else {
            Some(value)
        }
    }
    fn write(self, value: f64, field_value: f64) {
        set_named_hidden_value(value, self, field_value)
    }
}

impl StateKey for crate::runtime_state_key::NamedStateKey {
    fn read(self, value: f64) -> Option<f64> {
        // Use the site's existing checked receiver entry, rather than a
        // buffer-registry lookup followed by the general GC type classifier.
        let obj = crate::object::field_get_set::runtime_read_site::object_receiver(value)?;
        let result = unsafe {
            if self.bytes.starts_with(b"__perry") {
                self.read_own(obj)?
            } else {
                self.read_object(obj)
            }
        };
        (result.to_bits() != TAG_UNDEFINED).then_some(result)
    }
    fn write(self, value: f64, field_value: f64) {
        if let Some(obj) = crate::object::field_get_set::runtime_read_site::object_receiver(value)
            && unsafe { self.write_existing(obj, field_value) }
        {
            return;
        }
        set_named_hidden_value(value, hidden_key(self.bytes), field_value);
    }
}

#[inline]
pub(super) fn get_hidden_value(value: f64, key: impl StateKey) -> Option<f64> {
    key.read(value)
}

pub(crate) fn is_classic_stream_instance_value(value: f64) -> bool {
    read_slot(value, READABLE_FLAG_KEY).is_some() || read_slot(value, WRITABLE_FLAG_KEY).is_some()
}

pub(crate) fn is_classic_stream_instance_of(value: f64, constructor_name: &str) -> bool {
    if constructor_name == "Stream" {
        // The flags cover instances built by the stream constructors; a host
        // stream (`fs.createReadStream`) carries none, so it answers through
        // its prototype chain, as in node.
        return is_classic_stream_instance_value(value)
            || (object_ptr_from_value(value).is_some()
                && super::proto_methods::chain_reaches_stream_prototype(value, "Stream"));
    }
    if object_ptr_from_value(value).is_none() {
        return false;
    }
    // G1: an instance's class is its prototype chain, as in node. `Writable`
    // also answers for any classic stream with a writable side (node's
    // `Writable[Symbol.hasInstance]`: a Duplex is a Writable).
    match constructor_name {
        "Readable" | "Duplex" | "Transform" | "PassThrough" => {
            super::proto_methods::chain_reaches_stream_prototype(value, constructor_name)
        }
        "Writable" => {
            super::proto_methods::chain_reaches_stream_prototype(value, "Writable")
                || (is_classic_stream_instance_value(value)
                    && get_hidden_value(value, hidden_writable_flag_key()).is_some())
                || (crate::object::node_http2::native_handle(value).is_some()
                    && super::proto_methods::chain_reaches_stream_prototype(value, "Duplex"))
        }
        _ => false,
    }
}

/// Write a stream's runtime state: a record slot, or a named property.
#[inline]
pub(super) fn set_hidden_value(value: f64, key: impl StateKeyWrite, field_value: f64) {
    StateKeyWrite::write(key, value, field_value)
}

/// A named non-enumerable own property the runtime keeps on an object
/// (node's prototype-getter names such as `destroyed`, which Perry stores on
/// the stream, and helper objects' private keys). A key the object does not
/// have yet is DEFINED non-enumerable: `Object.keys`, `JSON.stringify` and
/// `for…in` skip it structurally. An existing key keeps its attributes and
/// is stored to as usual.
fn set_named_hidden_value(value: f64, key: *mut crate::string::StringHeader, field_value: f64) {
    let Some(obj) = object_ptr_from_value(value) else {
        return;
    };
    // SAFETY: a live ordinary object (checked above); nothing allocates
    // between the check and the presence probe.
    if unsafe { crate::object::object_ops::own_key_present(obj, key) } {
        js_object_set_field_by_name(obj, key, field_value);
        return;
    }
    define_internal_field(obj, key, field_value);
}

/// Give a stream being constructed its state record (`state_record.rs`).
pub(super) fn install_stream_state_layout(stream: f64) {
    ensure_record(stream);
}

/// [`set_hidden_value`] for a record slot.
pub(super) fn set_internal_value(value: f64, key: Slot, field_value: f64) {
    write_slot(value, key, field_value);
}

/// An own data property node shows as an ENUMERABLE own key of a stream
/// (`_readableState`, `_writableState`, `allowHalfOpen`): an ordinary store.
pub(super) fn set_visible_own_value(
    value: f64,
    key: crate::runtime_state_key::NamedStateKey,
    field_value: f64,
) {
    if object_ptr_from_value(value).is_some() {
        key.write_value(value, field_value);
    }
}

#[cold]
fn define_internal_field(
    obj: *mut ObjectHeader,
    key: *mut crate::string::StringHeader,
    value: f64,
) {
    let entry = crate::object::key_attrs::attr_bits_to_entry(
        crate::object::PropertyAttrs::new(true, false, true).bits,
    );
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj = scope.root_raw_mut_ptr(obj);
    let key = scope.root_string_ptr(key);
    let value = scope.root_nanbox_f64(value);
    // SAFETY: both are rooted; each call re-reads them from the handles.
    unsafe {
        obj.with_mut_ptr::<ObjectHeader, _>(|obj| {
            key.with_const_ptr::<crate::StringHeader, _>(|key| {
                crate::object::object_ops::ensure_key_in_keys_array_with_entry(obj, key, entry)
            })
        });
        // The key carries non-default attributes from its definition: the
        // holder publishes the descriptor fact (`OBJ_FLAG_HAS_DESCRIPTORS`)
        // like every other attribute install.
        obj.with_mut_ptr::<ObjectHeader, _>(|obj| {
            crate::object::descriptor_state::note_attrs_born_with_keys(obj as usize)
        });
        obj.with_mut_ptr::<ObjectHeader, _>(|obj| {
            key.with_const_ptr::<crate::StringHeader, _>(|key| {
                crate::object::object_ops::define_property_force_store_value(
                    obj,
                    key,
                    value.get_nanbox_f64(),
                )
            })
        });
    }
}

pub(super) fn has_truthy_hidden(stream: f64, key: impl StateKey) -> bool {
    get_hidden_value(stream, key)
        .is_some_and(|v| v.to_bits() != TAG_FALSE && crate::value::js_is_truthy(v) != 0)
}

/// The readable side of `stream` was destroyed, and with it the writable one
/// unless a program gave `stream` the state of another stream.
pub(super) fn stream_destroyed(stream: f64) -> bool {
    readable_side_flag(stream, Slot::Destroyed)
}

/// `destroy()` ran: the writable side takes nothing more, also when the
/// readable side was given the state of another stream since.
pub(super) fn writable_destroyed(stream: f64) -> bool {
    has_truthy_hidden(stream, Slot::Destroyed)
}

pub(super) fn stream_auto_destroy_enabled(stream: f64) -> bool {
    get_hidden_value(stream, hidden_stream_auto_destroy_key())
        .map(|v| v.to_bits() != TAG_FALSE)
        .unwrap_or(true)
}

pub(super) fn stream_emit_close_enabled(stream: f64) -> bool {
    get_hidden_value(stream, hidden_stream_emit_close_key())
        .map(|v| v.to_bits() != TAG_FALSE)
        .unwrap_or(true)
}

pub(super) fn mark_stream_closed_and_emit_close(stream: f64, after_end: bool) {
    mark_stream_closed(stream);
    emit_close(stream, after_end);
}

pub(super) fn emit_close(stream: f64, after_end: bool) {
    note_close_emitted(stream, after_end);
    if stream_emit_close_enabled(stream) || super::state_record::given_state_emits_close(stream) {
        let _ = emit_stream_event(stream, literal_string_value(b"close"), &[]);
    }
}

pub(super) fn mark_stream_destroyed(stream: f64) {
    set_hidden_value(stream, Slot::Destroyed, f64::from_bits(TAG_TRUE));
    super::state_record::set_side_destroyed(stream, true);
    refresh_readable_aborted_flag(stream);
    // autoDestroy at normal completion releases a native stream's codec.
    super::native_hooks::release_on_destroy(stream);
}

pub(super) fn readable_flowing_value(stream: f64) -> f64 {
    get_hidden_value(stream, Slot::ReadableFlowing).unwrap_or(f64::from_bits(TAG_NULL))
}

pub(super) fn readable_is_flowing(stream: f64) -> bool {
    readable_flowing_value(stream).to_bits() == TAG_TRUE
}

pub(super) fn readable_is_paused(stream: f64) -> bool {
    readable_flowing_value(stream).to_bits() == TAG_FALSE
}

pub(super) fn has_writable_side(stream: f64) -> bool {
    get_hidden_value(stream, hidden_writable_flag_key()).is_some()
}

/// Is a `push()` made before the scheduled resume buffered rather than
/// emitted? node's `state.sync` starts true, so it is; code that clears it
/// (`_readableState.sync = false`, as `@fastify/busboy`'s multipart parser
/// does on every part so a part's `'data'` lands before the next part
/// starts) gets its chunks emitted at once. The write lands as an own
/// property on the state view, which this reads.
pub(super) fn should_defer_initial_data_emit(stream: f64) -> bool {
    has_truthy_hidden(stream, hidden_readable_resume_scheduled_key())
        && !has_writable_side(stream)
        && !readable_state_sync_cleared(stream)
}

fn readable_state_sync_cleared(stream: f64) -> bool {
    if super::state_record::state_has_no_sync(stream) {
        return false;
    }
    let Some(obj) = object_ptr_from_value(stream) else {
        return false;
    };
    let view = crate::object::js_object_get_field_by_name_f64(obj, hidden_key(b"_readableState"));
    let Some(view_obj) = object_ptr_from_value(view) else {
        return false;
    };
    crate::object::js_object_get_field_by_name_f64(view_obj, hidden_key(b"sync")).to_bits()
        == TAG_FALSE
}

pub(super) fn set_readable_flowing(stream: f64, value: f64) {
    // node's `resume()` does nothing on a destroyed stream: no flow begins there,
    // and only one under way hands out data in front of an error.
    if value.to_bits() == TAG_TRUE && stream_destroyed(stream) {
        return;
    }
    if get_hidden_value(stream, hidden_readable_flag_key()).is_some() {
        set_hidden_value(stream, Slot::ReadableFlowing, value);
    }
}

pub(super) fn ensure_hidden_array(stream: f64, key: impl StateKey) -> f64 {
    if let Some(value) = get_hidden_value(stream, key) {
        return value;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let arr = box_pointer(crate::array::js_array_alloc(0) as *const u8);
    set_hidden_value(stream.get_nanbox_f64(), key, arr);
    arr
}

pub(super) fn buffer_pending_readable_chunk(stream: f64, chunk: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let chunk = scope.root_nanbox_f64(chunk);
    let pending = ensure_hidden_array(stream.get_nanbox_f64(), hidden_readable_pending_key());
    let arr = raw_ptr_from_value(pending) as *mut crate::array::ArrayHeader;
    let arr = crate::array::js_array_queue_push(arr, chunk.get_nanbox_f64());
    set_hidden_value(
        stream.get_nanbox_f64(),
        hidden_readable_pending_key(),
        box_pointer(arr as *const u8),
    );
}

pub(super) fn pending_readable_chunk_count(stream: f64) -> u32 {
    let pending = get_hidden_value(stream, hidden_readable_pending_key());
    pending_length(pending.unwrap_or(f64::from_bits(TAG_UNDEFINED)))
}

fn pending_length(pending: f64) -> u32 {
    if pending.to_bits() == TAG_UNDEFINED {
        return 0;
    }
    crate::array::js_array_length(raw_ptr_from_value(pending) as *const crate::array::ArrayHeader)
}

pub(super) fn emit_readable_data(stream: f64, chunk: f64) {
    let [destroyed, emitted, side] = read_slots(
        stream,
        [Slot::Destroyed, Slot::CloseEmitted, Slot::ReadableSideFlags],
    );
    if side_has(Slot::Destroyed, destroyed, side)
        || side_has(Slot::CloseEmitted, emitted, side)
            && super::state_record::reads_after_close(stream)
    {
        return;
    }
    emit_readable_data_unchecked(stream, chunk);
}

pub(super) fn emit_readable_data_unchecked(stream: f64, chunk: f64) {
    // The `data` listeners can collect; the pipe writes after them need the
    // moved stream and chunk (#11828).
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let chunk = scope.root_nanbox_f64(chunk);
    // One look at the record: every chunk comes here.
    let [encoding, disturbed, pipes_first] = read_slots(
        stream.get_nanbox_f64(),
        [
            Slot::ReadableEncoding,
            Slot::Disturbed,
            Slot::PipesBeforeData,
        ],
    );
    if JSValue::from_bits(encoding.to_bits()).is_any_string() {
        let (stream, waiting) = (stream.get_nanbox_f64(), chunk.get_nanbox_f64());
        let Some(decoded) = super::decode_readable_chunk_for_encoding(stream, waiting) else {
            return;
        };
        chunk.set_nanbox_f64(decoded);
    }
    if disturbed.to_bits() != TAG_TRUE {
        mark_disturbed(stream.get_nanbox_f64());
    }
    hand_out(&stream, &chunk, pipes_first.to_bits() == TAG_TRUE);
}

/// 'data' for the listeners and a write for the pipes, whichever came first: a
/// pipe is one more 'data' listener in node.
pub(super) fn hand_out(stream: &RuntimeHandle<'_>, chunk: &RuntimeHandle<'_>, pipes_first: bool) {
    let write =
        || write_chunk_to_pipe_destinations(stream.get_nanbox_f64(), chunk.get_nanbox_f64());
    if pipes_first {
        write();
    }
    let event = literal_string_value(b"data");
    let _ = emit_stream_event(stream.get_nanbox_f64(), event, &[chunk.get_nanbox_f64()]);
    if !pipes_first {
        write();
    }
}

/// 'data' for a chunk taken from the buffer. After a failed `_read` node's
/// `flow()` still takes the chunks, but emits none.
fn emit_buffered_data(stream: f64, chunk: f64) {
    if !super::read_more::read_failed(stream) && !super::state_record::reads_after_close(stream) {
        emit_readable_data_unchecked(stream, chunk);
    }
}

pub(super) fn flush_pending_readable_chunks(stream: f64) {
    let [flow, destroyed, side, ended, pending] = read_slots(
        stream,
        [
            Slot::ReadableFlowing,
            Slot::Destroyed,
            Slot::ReadableSideFlags,
            Slot::Ended,
            Slot::ReadablePending,
        ],
    );
    if flow.to_bits() != TAG_TRUE
        || (side_has(Slot::Destroyed, destroyed, side) && !hands_out_before_error(stream))
    {
        return;
    }
    // EOF rules out a read hook; an absent private queue has no head to
    // deliver. The public buffer still gets its ordinary Get at drain time.
    if pending.to_bits() == TAG_UNDEFINED && ended.to_bits() == TAG_TRUE {
        // Queuing the end can collect (#11828).
        let scope = crate::gc::RuntimeHandleScope::new();
        let stream = scope.root_nanbox_f64(stream);
        schedule_readable_end(stream.get_nanbox_f64());
        super::write_state::readable_maybe_read_more(stream.get_nanbox_f64());
        return;
    }
    flow_buffered(stream, false);
}

/// The loop of [`flush_pending_readable_chunks`]. A `data` listener can give the
/// stream another state (`replaced`). node's `flow()` asks the state it began
/// with whether it flows, so it reads the new one to its end, or until 'error'
/// or 'close' is emitted.
pub(super) fn flow_buffered(stream: f64, mut replaced: bool) {
    // Calling listeners can collect (#11828).
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let s = &stream;
    // node's `flow()`: each `read()` first lets a `_read` hook read ahead
    // (a chunk it pushes synchronously queues behind the head), then hands
    // out the head chunk. Chunks pushed by listeners queue behind too.
    let mut hook = None;
    let mut has_hook = |stream: f64| *hook.get_or_insert_with(|| has_read_hook(stream));
    let pending = || {
        raw_ptr_from_value(ensure_hidden_array(
            s.get_nanbox_f64(),
            hidden_readable_pending_key(),
        )) as *mut crate::array::ArrayHeader
    };
    let chunk = scope.root_nanbox_f64(f64::from_bits(TAG_UNDEFINED));
    // A listener that destroys the stream does not stop the flow under way: what
    // is buffered still comes, until 'error' or 'close' is emitted.
    let goes_on = |replaced: bool| {
        let stream = s.get_nanbox_f64();
        if !replaced {
            if !readable_is_flowing(stream) {
                return false;
            }
            if !stream_destroyed(stream) {
                return true;
            }
        }
        // After a failed `_read`, `hand_out_rest` below goes on.
        !super::read_more::read_failed(stream)
            && readable_hidden_error(stream).is_none()
            && !has_truthy_hidden(stream, Slot::CloseEmitted)
    };
    let mut first = !replaced;
    let mut took_last = false;
    loop {
        let mut has_read = false;
        if !replaced {
            match super::steps::flow(s, &chunk, first, &mut has_hook) {
                super::steps::Turn::General => {}
                super::steps::Turn::Read => has_read = true,
                super::steps::Turn::Done => {
                    first = false;
                    took_last = false;
                    replaced |= super::follow_replaced_state(s.get_nanbox_f64());
                    continue;
                }
            }
        }
        if !goes_on(replaced) {
            break;
        }
        let [reading, ended, waiting] = read_slots(
            s.get_nanbox_f64(),
            [
                hidden_read_invoked_key(),
                hidden_ended_key(),
                Slot::ReadablePending,
            ],
        );
        let mut ended = ended.to_bits() == TAG_TRUE;
        // node's `read()` never calls `_read` after EOF: an ended stream does
        // not even look its hook up.
        let reads_ahead =
            !has_read && reading.to_bits() != TAG_TRUE && !ended && has_hook(s.get_nanbox_f64());
        if pending_length(waiting) == 0 {
            if !reads_ahead {
                break;
            }
            super::read_ahead(s.get_nanbox_f64(), 0.0);
            if pending_readable_chunk_count(s.get_nanbox_f64()) == 0 {
                break;
            }
            continue;
        }
        if reads_ahead {
            // node's `flowSync()` holds the one buffered chunk of a byte stream
            // outside the buffer for this call, and a throw loses it.
            let held = first
                && pending_readable_chunk_count(s.get_nanbox_f64()) == 1
                && !readable_object_mode(s.get_nanbox_f64())
                && get_hidden_value(s.get_nanbox_f64(), Slot::ReadableEncoding)
                    .is_none_or(|encoding| encoding.to_bits() == TAG_NULL);
            let head = crate::array::js_array_get_f64(pending(), 0);
            super::read_ahead(
                s.get_nanbox_f64(),
                super::read_more::chunk_units(s.get_nanbox_f64(), head),
            );
            if held
                && super::read_more::has_rest(s.get_nanbox_f64())
                && super::read_more::read_threw(s.get_nanbox_f64())
            {
                let lost = crate::array::js_array_shift_f64(pending());
                super::readable_from_promises::consume_readable_buffered_front(
                    s.get_nanbox_f64(),
                    lost,
                );
            }
            if !goes_on(replaced) {
                break;
            }
            ended = stream_hidden_ended(s.get_nanbox_f64());
        }
        first = false;
        chunk.set_nanbox_f64(crate::array::js_array_shift_f64(pending()));
        super::readable_from_promises::consume_readable_buffered_front(
            s.get_nanbox_f64(),
            chunk.get_nanbox_f64(),
        );
        // node's `read()` of the last chunk behind EOF ends the stream, also when
        // the chunk pauses it.
        took_last = ended && pending_readable_chunk_count(s.get_nanbox_f64()) == 0;
        emit_buffered_data(s.get_nanbox_f64(), chunk.get_nanbox_f64());
        replaced |= super::follow_replaced_state(s.get_nanbox_f64());
    }
    super::read_more::hand_out_rest(s.get_nanbox_f64());
    if stream_hidden_ended(s.get_nanbox_f64())
        && pending_readable_chunk_count(s.get_nanbox_f64()) == 0
        && !stream_destroyed(s.get_nanbox_f64())
    {
        if !readable_is_paused(s.get_nanbox_f64()) {
            schedule_readable_end(s.get_nanbox_f64());
        } else if took_last {
            schedule_readable_end_next_tick(s.get_nanbox_f64());
        }
    }
    // The flow consumed the buffer: node's `_read` (a held transform
    // completion, a parked codec).
    super::write_state::readable_maybe_read_more(s.get_nanbox_f64());
}

pub(super) fn readable_data_listener_added(stream: f64) {
    if get_hidden_value(stream, hidden_readable_flag_key()).is_none()
        || super::async_iterator::note_data_reader(stream)
        || readable_is_paused(stream)
        || super::read_more::has_rest(stream)
    {
        return;
    }
    if !super::readable_from_iterator::read_by_listener(stream) {
        set_readable_flowing(stream, f64::from_bits(TAG_TRUE));
    }
    schedule_readable_resume(stream);
}

pub(super) fn readable_listener_added(stream: f64) {
    if get_hidden_value(stream, hidden_readable_flag_key()).is_none() {
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let s = || stream.get_nanbox_f64();
    let empty = get_hidden_value(s(), hidden_buffered_key()).unwrap_or(0.0) <= 0.0;
    if empty && stream_hidden_ended(s()) {
        let [emitted, scheduled] =
            read_slots(s(), [hidden_end_emitted_key(), hidden_end_scheduled_key()]);
        if crate::value::js_is_truthy(emitted) == 0 && crate::value::js_is_truthy(scheduled) == 0 {
            // Nobody listened when the stream ended: node emits the event now,
            // and its `read(0)` ends the stream.
            queue_readable_event(s());
            super::read_more::schedule_read_zero(s());
        }
        return;
    }
    if readable_is_flowing(s()) && super::readable_from_iterator::read_by_listener(s()) {
        set_hidden_value(s(), Slot::ReadableFlowing, f64::from_bits(TAG_NULL));
    }
    if empty && has_read_hook(s()) && !super::read_in_flight(s()) {
        super::read_more::schedule_read_zero(s());
    }
    schedule_readable_event(s());
}

pub(super) fn schedule_readable_resume(stream: f64) {
    if has_truthy_hidden(stream, hidden_readable_resume_scheduled_key()) {
        return;
    }
    set_hidden_value(
        stream,
        hidden_readable_resume_scheduled_key(),
        f64::from_bits(TAG_TRUE),
    );
    // node's `resume()`: `process.nextTick(resume_, stream, state)`.
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let closure = js_closure_alloc(crate::fn_info!(ns_readable_resume_tick, 0), 2);
    js_closure_set_capture_ptr(closure, 0, stream.get_nanbox_u64() as i64);
    let state = super::state_record::held_readable_state(stream.get_nanbox_f64());
    js_closure_set_capture_f64(closure, 1, state);
    queue_tick_after_close(stream.get_nanbox_f64(), closure as i64);
}

/// A tick, but behind the 'close' of `stream` when that is queued: it is a
/// microtask here, which a tick queued from a tick would overtake.
fn queue_tick_after_close(stream: f64, job: i64) {
    if has_truthy_hidden(stream, Slot::CloseScheduled) {
        crate::builtins::js_queue_microtask(job);
    } else {
        crate::builtins::js_queue_next_tick(job);
    }
}

/// node's `pause()` does nothing on a destroyed stream, so a listener or a full
/// pipe destination cannot stop the rest a failed `_read` left in the buffer.
pub(super) fn pause_readable_stream(stream: f64) -> f64 {
    if get_hidden_value(stream, hidden_readable_flag_key()).is_some()
        && !readable_is_paused(stream)
        && !stream_destroyed(stream)
    {
        // The 'pause' listeners can collect.
        let scope = crate::gc::RuntimeHandleScope::new();
        let stream = scope.root_nanbox_f64(stream);
        set_readable_flowing(stream.get_nanbox_f64(), f64::from_bits(TAG_FALSE));
        let event = literal_string_value(b"pause");
        let _ = emit_stream_event(stream.get_nanbox_f64(), event, &[]);
        return stream.get_nanbox_f64();
    }
    stream
}

pub(super) fn pause_readable_stream_after_unpipe(stream: f64) {
    if !stream_hidden_ended(stream) && !has_truthy_hidden(stream, hidden_end_emitted_key()) {
        pause_readable_stream(stream);
    }
}

/// node's `resume()`: the flow starts on the next tick, so a listener or a
/// `pipe()` that comes later in this one still gets what is buffered.
pub(super) fn resume_readable_stream(stream: f64) -> f64 {
    let [readable, destroyed, side] = read_slots(
        stream,
        [Slot::ReadableFlag, Slot::Destroyed, Slot::ReadableSideFlags],
    );
    if readable.to_bits() == TAG_UNDEFINED
        || side_has(Slot::Destroyed, destroyed, side)
        || super::async_iterator::note_data_reader(stream)
    {
        return stream;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let s = || stream.get_nanbox_f64();
    // Not paused either: a later 'data' listener starts the flow.
    let flow = if super::readable_from_iterator::read_by_listener(s()) {
        TAG_NULL
    } else {
        TAG_TRUE
    };
    set_hidden_value(s(), Slot::ReadableFlowing, f64::from_bits(flow));
    schedule_readable_resume(s());
    s()
}

/// `resume()` for the reader that takes the chunks itself: they flow at once.
pub(super) fn flow_readable_stream(stream: f64) -> f64 {
    let [readable, destroyed, side] = read_slots(
        stream,
        [Slot::ReadableFlag, Slot::Destroyed, Slot::ReadableSideFlags],
    );
    if readable.to_bits() == TAG_UNDEFINED || side_has(Slot::Destroyed, destroyed, side) {
        return stream;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let s = || stream.get_nanbox_f64();
    if super::readable_from_iterator::read_by_listener(s()) {
        // Not paused either: a later 'data' listener starts the flow.
        set_hidden_value(s(), Slot::ReadableFlowing, f64::from_bits(TAG_NULL));
        schedule_readable_resume(s());
        return s();
    }
    set_hidden_value(s(), Slot::ReadableFlowing, f64::from_bits(TAG_TRUE));
    // Behind a 'close' that is queued, as in node.
    if has_truthy_hidden(s(), Slot::CloseScheduled) {
        schedule_readable_resume(s());
        return s();
    }
    flush_pending_readable_chunks(s());
    schedule_readable_from_drain(s());
    let [ended, pending, flow] = read_slots(
        s(),
        [Slot::Ended, Slot::ReadablePending, Slot::ReadableFlowing],
    );
    if crate::value::js_is_truthy(ended) != 0
        && pending_length(pending) == 0
        && flow.to_bits() != TAG_FALSE
    {
        schedule_readable_end(s());
    }
    schedule_readable_resume(s());
    s()
}

pub(super) fn pipe_destinations(stream: f64) -> f64 {
    ensure_hidden_array(stream, hidden_stream_pipes_key())
}

pub(super) fn pipe_no_end_destinations(stream: f64) -> f64 {
    ensure_hidden_array(stream, hidden_stream_pipe_no_end_key())
}

pub(super) fn pipe_destination_contains(stream: f64, dest: f64) -> bool {
    let arr_value = pipe_destinations(stream);
    let arr = raw_ptr_from_value(arr_value) as *const crate::array::ArrayHeader;
    let len = crate::array::js_array_length(arr);
    for i in 0..len {
        if crate::array::js_array_get_f64(arr, i).to_bits() == dest.to_bits() {
            return true;
        }
    }
    false
}

pub(super) fn pipe_no_end_destination_contains(stream: f64, dest: f64) -> bool {
    let arr_value = pipe_no_end_destinations(stream);
    let arr = raw_ptr_from_value(arr_value) as *const crate::array::ArrayHeader;
    let len = crate::array::js_array_length(arr);
    for i in 0..len {
        if crate::array::js_array_get_f64(arr, i).to_bits() == dest.to_bits() {
            return true;
        }
    }
    false
}

pub(super) fn add_pipe_no_end_destination(stream: f64, dest: f64) {
    if dest.to_bits() == TAG_UNDEFINED || pipe_no_end_destination_contains(stream, dest) {
        return;
    }
    let arr_value = pipe_no_end_destinations(stream);
    let arr = raw_ptr_from_value(arr_value) as *mut crate::array::ArrayHeader;
    let arr = crate::array::js_array_push_f64(arr, dest);
    set_hidden_value(
        stream,
        hidden_stream_pipe_no_end_key(),
        box_pointer(arr as *const u8),
    );
}

pub(super) fn pipe_stream_to_destination(stream: f64, dest: f64, end_dest: bool) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let dest = scope.root_nanbox_f64(dest);
    add_pipe_destination(stream.get_nanbox_f64(), dest.get_nanbox_f64());
    if !end_dest {
        add_pipe_no_end_destination(stream.get_nanbox_f64(), dest.get_nanbox_f64());
    }
    install_pipe_destination_listeners(stream.get_nanbox_f64(), dest.get_nanbox_f64());
    let _ = emit_stream_event(
        dest.get_nanbox_f64(),
        literal_string_value(b"pipe"),
        &[stream.get_nanbox_f64()],
    );
    if has_truthy_hidden(stream.get_nanbox_f64(), hidden_end_emitted_key()) {
        // node's `pipe`: `if (state.endEmitted) process.nextTick(endFn)`.
        let tick = js_closure_alloc(crate::fn_info!(end_late_destinations, 0), 1);
        js_closure_set_capture_f64(tick, 0, stream.get_nanbox_f64());
        crate::builtins::js_queue_next_tick(tick as i64);
    }
    if !readable_is_flowing(stream.get_nanbox_f64()) {
        resume_readable_stream(stream.get_nanbox_f64());
    }
    dest.get_nanbox_f64()
}

extern "C" fn end_late_destinations(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    end_pipe_destinations(js_closure_get_capture_f64(closure, 0));
    f64::from_bits(TAG_UNDEFINED)
}

fn is_small_native_handle_destination(value: f64) -> bool {
    let bits = value.to_bits();
    if (bits >> 48) as u16 != 0x7FFD {
        return false;
    }
    let raw = bits & 0x0000_FFFF_FFFF_FFFF;
    raw > 0 && raw < 0x0010_0000
}

fn call_small_native_pipe_method(
    dest: f64,
    method: crate::runtime_state_key::NamedStateKey,
    args: &[f64],
) -> f64 {
    unsafe { method.call_value(dest, args.as_ptr(), args.len()) }
}

/// The array `read` gives without the first `value`, as a new array. `None` when
/// it is not there.
pub(super) fn without_value<'s>(
    scope: &'s crate::gc::RuntimeHandleScope,
    stream: &RuntimeHandle<'_>,
    value: &RuntimeHandle<'_>,
    read: fn(f64) -> f64,
) -> Option<RuntimeHandle<'s>> {
    let live =
        || raw_ptr_from_value(read(stream.get_nanbox_f64())) as *const crate::array::ArrayHeader;
    let out = scope.root_nanbox_f64(box_pointer(crate::array::js_array_alloc(0) as *const u8));
    let mut found = false;
    for i in 0..crate::array::js_array_length(live()) {
        let current = crate::array::js_array_get_f64(live(), i);
        if !found && current.to_bits() == value.get_nanbox_u64() {
            found = true;
            continue;
        }
        let kept = raw_ptr_from_value(out.get_nanbox_f64()) as *mut crate::array::ArrayHeader;
        let kept = crate::array::js_array_push_f64(kept, current);
        out.set_nanbox_f64(box_pointer(kept as *const u8));
    }
    found.then_some(out)
}

pub(super) fn remove_pipe_no_end_destination_once(stream: f64, dest: f64) -> bool {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let dest = scope.root_nanbox_f64(dest);
    let Some(rest) = without_value(&scope, &stream, &dest, pipe_no_end_destinations) else {
        return false;
    };
    set_hidden_value(
        stream.get_nanbox_f64(),
        hidden_stream_pipe_no_end_key(),
        rest.get_nanbox_f64(),
    );
    true
}

pub(super) fn unpipe_destination(stream: f64, dest: f64) -> bool {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let dest = scope.root_nanbox_f64(dest);
    let Some(rest) = without_value(&scope, &stream, &dest, pipe_destinations) else {
        return false;
    };
    set_hidden_value(
        stream.get_nanbox_f64(),
        hidden_stream_pipes_key(),
        rest.get_nanbox_f64(),
    );
    remove_pipe_no_end_destination_once(stream.get_nanbox_f64(), dest.get_nanbox_f64());
    if rooted_array_len(&rest) == 0 {
        pause_readable_stream_after_unpipe(stream.get_nanbox_f64());
    }
    forget_drain_of(&stream, &dest);
    let event = literal_string_value(b"unpipe");
    let _ = emit_stream_event(dest.get_nanbox_f64(), event, &[stream.get_nanbox_f64()]);
    true
}

/// `unpipe(dest)`, which gives the stream back.
pub(super) fn unpipe(stream: f64, dest: f64) -> f64 {
    // The 'unpipe' and 'pause' listeners can collect.
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    if dest.to_bits() == TAG_UNDEFINED {
        unpipe_all_destinations(stream.get_nanbox_f64());
    } else {
        unpipe_destination(stream.get_nanbox_f64(), dest);
    }
    stream.get_nanbox_f64()
}

pub(super) fn schedule_readable_from_drain(stream: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    if readable_hidden_chunks(stream.get_nanbox_f64()).is_none() {
        return;
    }
    let [scheduled, waiting, flow, destroyed, side] = read_slots(
        stream.get_nanbox_f64(),
        [
            hidden_drain_scheduled_key(),
            super::readable_from_promises::hidden_readable_from_promise_pending_key(),
            Slot::ReadableFlowing,
            Slot::Destroyed,
            Slot::ReadableSideFlags,
        ],
    );
    if crate::value::js_is_truthy(scheduled) != 0
        || crate::value::js_is_truthy(waiting) != 0
        || flow.to_bits() == TAG_FALSE
        || side_has(Slot::Destroyed, destroyed, side)
    {
        return;
    }
    set_hidden_value(
        stream.get_nanbox_f64(),
        hidden_drain_scheduled_key(),
        f64::from_bits(TAG_TRUE),
    );
    let closure = js_closure_alloc(crate::fn_info!(ns_readable_from_drain, 0), 2);
    js_closure_set_capture_ptr(closure, 0, stream.get_nanbox_f64().to_bits() as i64);
    let state = super::state_record::held_readable_state(stream.get_nanbox_f64());
    js_closure_set_capture_f64(closure, 1, state);
    crate::builtins::js_queue_microtask(closure as i64);
}

pub(super) fn schedule_readable_end(stream: f64) {
    // Behind the chunk that a loop just took.
    let next_tick = super::async_iterator::loop_reads(stream)
        || has_truthy_hidden(stream, Slot::LoopReadsBuffer);
    schedule_readable_end_with(stream, next_tick);
}

/// HTTP IncomingMessage's empty `read(0)` path uses Node's next-tick end job.
pub(super) fn schedule_readable_end_next_tick(stream: f64) {
    schedule_readable_end_with(stream, true);
}

fn schedule_readable_end_with(stream: f64, next_tick: bool) {
    let [emitted, scheduled] = read_slots(
        stream,
        [hidden_end_emitted_key(), hidden_end_scheduled_key()],
    );
    if crate::value::js_is_truthy(emitted) != 0 || crate::value::js_is_truthy(scheduled) != 0 {
        return;
    }
    set_hidden_value(stream, hidden_end_scheduled_key(), f64::from_bits(TAG_TRUE));
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let info = if next_tick {
        crate::fn_info!(http_read_zero_end, 0)
    } else {
        crate::fn_info!(ns_readable_end_microtask, 0)
    };
    let was_read = pending_readable_chunk_count(stream.get_nanbox_f64()) == 0
        && (readable_is_flowing(stream.get_nanbox_f64())
            || has_truthy_hidden(stream.get_nanbox_f64(), hidden_disturbed_key()));
    let closure = js_closure_alloc(info, 2);
    js_closure_set_capture_ptr(closure, 0, stream.get_nanbox_u64() as i64);
    js_closure_set_capture_f64(
        closure,
        1,
        f64::from_bits(if was_read { TAG_TRUE } else { TAG_FALSE }),
    );
    if next_tick {
        queue_tick_after_close(stream.get_nanbox_f64(), closure as i64);
    } else {
        crate::builtins::js_queue_microtask(closure as i64);
    }
}

extern "C" fn http_read_zero_end(
    closure: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream =
        scope.root_nanbox_f64(f64::from_bits(js_closure_get_capture_ptr(closure, 0) as u64));
    let s = || stream.get_nanbox_f64();
    set_hidden_value(s(), hidden_end_scheduled_key(), f64::from_bits(TAG_FALSE));
    // The stream that gave its state away can hold it again since the `read()`.
    super::follow_replaced_state(s());
    // A finish listener can unshift data or destroy the request before the
    // tick. As in node, only an error or an emitted 'close' suppresses 'end'.
    if get_hidden_value(s(), hidden_buffered_key()).unwrap_or(0.0) == 0.0
        && pending_readable_chunk_count(s()) == 0
        && readable_hidden_error(s()).is_none()
        && !readable_side_flag(s(), Slot::CloseEmitted)
    {
        emit_readable_end(s(), true);
    }
    f64::from_bits(TAG_UNDEFINED)
}

pub(super) fn emit_readable_end_once(stream: f64) {
    emit_readable_end(stream, false);
}

fn emit_readable_end(stream: f64, explicit_zero_read: bool) {
    // `end` listeners can collect before the pipes are ended (#11828).
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let s = &stream;
    // 'close' alone does not rule 'end' out: the one of a request that got a new
    // state can come before the new data is read.
    if !has_truthy_hidden(s.get_nanbox_f64(), hidden_end_emitted_key())
        && !super::read_more::read_failed(s.get_nanbox_f64())
        && !readable_errored(s.get_nanbox_f64())
        && !super::state_record::reads_after_close(s.get_nanbox_f64())
        && !(readable_side_flag(s.get_nanbox_f64(), Slot::CloseEmitted)
            && (errored_value(s.get_nanbox_f64()).is_some()
                || writable_errored_value(s.get_nanbox_f64()).is_some()))
    {
        if pending_readable_chunk_count(s.get_nanbox_f64()) > 0 {
            if !readable_is_paused(s.get_nanbox_f64()) {
                flush_pending_readable_chunks(s.get_nanbox_f64());
            }
            if pending_readable_chunk_count(s.get_nanbox_f64()) > 0
                || readable_is_paused(s.get_nanbox_f64())
            {
                return;
            }
        } else if !explicit_zero_read
            && readable_is_paused(s.get_nanbox_f64())
            && !has_truthy_hidden(s.get_nanbox_f64(), hidden_disturbed_key())
        {
            return;
        }
        set_hidden_value(
            s.get_nanbox_f64(),
            hidden_end_emitted_key(),
            f64::from_bits(TAG_TRUE),
        );
        mark_stream_ended(s.get_nanbox_f64());
        refresh_readable_aborted_flag(s.get_nanbox_f64());
        let _ = emit_stream_event(s.get_nanbox_f64(), literal_string_value(b"end"), &[]);
        end_pipe_destinations(s.get_nanbox_f64());
        // autoDestroy tears readable-only streams down after 'end'. Duplex
        // streams defer `close` until both readable `end` and writable
        // `finish` have fired; whichever side finishes second performs the
        // close. Refs node-suite/stream/readable/closed-flag.
        if stream_auto_destroy_enabled(s.get_nanbox_f64()) {
            let writable_pending = get_hidden_value(s.get_nanbox_f64(), hidden_writable_flag_key())
                .is_some()
                && !has_truthy_hidden(s.get_nanbox_f64(), hidden_finish_emitted_key());
            if !writable_pending {
                super::destroy_state::destroy_stream_after_end(s.get_nanbox_f64());
            }
        }
        // Behind the 'close' that the destroy above queued.
        super::async_iterator::end_waiting_read(s.get_nanbox_f64());
    }
}

pub(super) fn unshift_readable_buffered_chunk(stream: f64, chunk: f64) {
    let existing = readable_hidden_chunks(stream).unwrap_or_else(|| {
        let arr = crate::array::js_array_alloc(0);
        box_pointer(arr as *const u8)
    });
    if !is_array_like_value(existing) {
        return;
    }
    let arr = raw_ptr_from_value(existing) as *mut crate::array::ArrayHeader;
    let arr = crate::array::js_array_unshift_f64(arr, chunk);
    set_hidden_value(stream, hidden_chunks_key(), box_pointer(arr as *const u8));
}

pub(super) fn unshift_pending_readable_chunk(stream: f64, chunk: f64) {
    let pending = ensure_hidden_array(stream, hidden_readable_pending_key());
    let arr = raw_ptr_from_value(pending) as *mut crate::array::ArrayHeader;
    let arr = crate::array::js_array_unshift_f64(arr, chunk);
    set_hidden_value(
        stream,
        hidden_readable_pending_key(),
        box_pointer(arr as *const u8),
    );
}

pub(super) fn drain_readable_from_events(stream: f64) {
    // Listeners, pipe writes and the source iterator all run user code, which
    // can collect, so hold the stream and every chunk in handles (#11828).
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let s = &stream;
    if !readable_is_flowing(s.get_nanbox_f64()) || stream_destroyed(s.get_nanbox_f64()) {
        return;
    }
    // Pushed chunks wait in the pending list too, and only the flow takes them
    // off both lists: the copy below would hand them out twice.
    let pending = pending_readable_chunk_count(s.get_nanbox_f64());
    if pending > 0
        && readable_hidden_chunks(s.get_nanbox_f64())
            .filter(|chunks| is_array_like_value(*chunks))
            .is_some_and(|chunks| pending_length(chunks) == pending)
    {
        flush_pending_readable_chunks(s.get_nanbox_f64());
        return;
    }
    // Take the head each time: a listener can pause, read or destroy, and the
    // rest must cost nothing then.
    let head = scope.root_nanbox_f64(f64::from_bits(TAG_UNDEFINED));
    // What still comes once a listener destroyed the stream: node reads the
    // source ahead only up to the high-water mark.
    let mut read_ahead = super::read_more::high_water_mark(s.get_nanbox_f64());
    loop {
        let [flow, destroyed, side] = read_slots(
            s.get_nanbox_f64(),
            [
                Slot::ReadableFlowing,
                Slot::Destroyed,
                Slot::ReadableSideFlags,
            ],
        );
        let Some(chunks) = readable_hidden_chunks(s.get_nanbox_f64()) else {
            break;
        };
        if is_array_like_value(chunks) {
            let chunks = raw_ptr_from_value(chunks) as *const crate::array::ArrayHeader;
            if crate::array::js_array_length(chunks) == 0 {
                break;
            }
            head.set_nanbox_f64(crate::array::js_array_get_f64(chunks, 0));
        } else if readable_chunks_nonempty(s.get_nanbox_f64()) {
            head.set_nanbox_f64(chunks);
        } else {
            break;
        }
        if flow.to_bits() != TAG_TRUE {
            return;
        }
        let destroyed = side_has(Slot::Destroyed, destroyed, side);
        if !destroyed
            && super::readable_from_promises::attach_readable_from_promise_chunk(
                s.get_nanbox_f64(),
                head.get_nanbox_f64(),
            )
        {
            return;
        }
        if destroyed {
            if read_ahead <= 0.0 || crate::promise::js_value_is_promise(head.get_nanbox_f64()) != 0
            {
                return;
            }
            read_ahead -= super::read_more::chunk_units(s.get_nanbox_f64(), head.get_nanbox_f64());
        }
        // Nothing above collects or runs user code once it goes on.
        super::readable_from_promises::consume_front_of(
            s.get_nanbox_f64(),
            chunks,
            head.get_nanbox_f64(),
        );
        if destroyed {
            emit_readable_data_unchecked(s.get_nanbox_f64(), head.get_nanbox_f64());
            continue;
        }
        emit_buffered_data(s.get_nanbox_f64(), head.get_nanbox_f64());
    }
    if !stream_destroyed(s.get_nanbox_f64())
        && !has_truthy_hidden(s.get_nanbox_f64(), hidden_transform_finishing_key())
        && readable_drain_may_end(s.get_nanbox_f64())
    {
        emit_readable_end_once(s.get_nanbox_f64());
    }
}

pub(super) fn is_array_like_value(value: f64) -> bool {
    let raw = raw_ptr_from_value(value);
    if raw < 0x10000 || crate::buffer::is_registered_buffer(raw) {
        return false;
    }
    unsafe {
        matches!(
            gc_type_for_ptr(raw),
            Some(crate::gc_array_type_pat!() | crate::gc::GC_TYPE_LAZY_ARRAY)
        )
    }
}

pub(super) fn readable_hidden_chunks(value: f64) -> Option<f64> {
    get_hidden_value(value, hidden_chunks_key())
}

pub(super) fn readable_object_mode(value: f64) -> bool {
    has_truthy_hidden(value, Slot::ReadableObjectMode)
}

pub(super) fn readable_chunks_nonempty(stream: f64) -> bool {
    let Some(chunks) = readable_hidden_chunks(stream) else {
        return false;
    };
    if is_array_like_value(chunks) {
        let raw = raw_ptr_from_value(chunks);
        return raw >= 0x10000
            && crate::array::js_array_length(raw as *const crate::array::ArrayHeader) > 0;
    }
    is_single_chunk_value(chunks)
}

/// The error of a stream that has emitted 'error'.
pub(super) fn readable_hidden_error(value: f64) -> Option<f64> {
    readable_side_errors(value)[0]
}

/// node's `errored`: set by `destroy(err)` itself, before 'error' is emitted.
/// Code that would stop listening for the event asks
/// [`readable_hidden_error`] instead, or nobody would hear it.
pub(super) fn errored_value(stream: f64) -> Option<f64> {
    let [emitted, given] = readable_side_errors(stream);
    given.or(emitted)
}

/// [`errored_value`] of the writable side.
pub(super) fn writable_errored_value(stream: f64) -> Option<f64> {
    get_hidden_value(stream, Slot::DestroyError)
        .or_else(|| get_hidden_value(stream, hidden_error_key()))
}

/// The stream itself failed: node's `state.errored`, which no `emit('error')`
/// of the program sets.
pub(super) fn stream_errored(stream: f64) -> bool {
    get_hidden_value(stream, Slot::DestroyError).is_some_and(|err| err.to_bits() != TAG_UNDEFINED)
}

/// [`stream_errored`] of the readable side, which can have the state of another
/// stream.
pub(super) fn readable_errored(stream: f64) -> bool {
    readable_side_errors(stream)[1].is_some()
}

/// Whether a destroyed stream still hands out what it holds. In node a flow
/// that is under way does so until `'error'` is emitted, so the data in front
/// of a `push()` behind the end is not lost. A failed `_read` is not asked
/// here: `read_more::hand_out_rest` hands out what it left.
fn hands_out_before_error(stream: f64) -> bool {
    stream_hidden_ended(stream)
        && readable_errored(stream)
        && readable_hidden_error(stream).is_none()
        && !readable_side_flag(stream, Slot::CloseEmitted)
        && !super::read_more::read_failed(stream)
}

pub(super) fn hands_out_nothing(stream: f64) -> bool {
    stream_destroyed(stream) && !hands_out_before_error(stream)
}

pub(super) fn stream_hidden_ended(value: f64) -> bool {
    get_hidden_value(value, hidden_ended_key()).is_some_and(|v| crate::value::js_is_truthy(v) != 0)
}

/// node's `_writableState.ending`: `end()` was called on the writable side.
/// A Duplex keeps it apart from the readable side's `ended`
/// ([`stream_hidden_ended`]); the two sides end independently.
pub(super) fn writable_side_ended(stream: f64) -> bool {
    has_truthy_hidden(stream, Slot::WritableEnded)
}

pub(super) fn readable_aborted_value(stream: f64) -> f64 {
    if get_hidden_value(stream, hidden_readable_flag_key()).is_none() {
        return f64::from_bits(TAG_FALSE);
    }
    let destroyed = stream_destroyed(stream);
    let errored = readable_hidden_error(stream).is_some();
    let ended = stream_hidden_ended(stream) || has_truthy_hidden(stream, hidden_end_emitted_key());
    if (destroyed || errored) && !ended {
        f64::from_bits(TAG_TRUE)
    } else {
        f64::from_bits(TAG_FALSE)
    }
}

pub(super) fn refresh_readable_aborted_flag(stream: f64) {
    if get_hidden_value(stream, hidden_readable_flag_key()).is_some() {
        set_hidden_value(
            stream,
            Slot::ReadableAborted,
            readable_aborted_value(stream),
        );
    }
}

pub(super) fn writable_hidden_write(value: f64) -> Option<f64> {
    get_hidden_value(value, hidden_write_key())
}

pub(super) fn writable_hidden_writev(value: f64) -> Option<f64> {
    get_hidden_value(value, hidden_writev_key())
}

pub(super) fn transform_hidden_callback(value: f64) -> Option<f64> {
    get_hidden_value(value, hidden_transform_callback_key())
}

pub(super) fn transform_hidden_flush(value: f64) -> Option<f64> {
    get_hidden_value(value, hidden_transform_flush_key())
}

pub(super) fn writable_hidden_final(value: f64) -> Option<f64> {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(value);
    let visible = crate::runtime_state_key!(b"_final").read_value(stream.get_nanbox_f64());
    // `Transform.prototype._final` is a builtin, not a user hook.
    if super::user_hook_value(visible).is_some() {
        Some(visible)
    } else {
        get_hidden_value(stream.get_nanbox_f64(), hidden_writable_final_key())
    }
}

pub(super) fn is_transform_stream(stream: f64) -> bool {
    has_truthy_hidden(stream, hidden_transform_flag_key())
        || transform_hidden_callback(stream).is_some()
        || transform_hidden_flush(stream).is_some()
        || has_truthy_hidden(stream, hidden_transform_passthrough_key())
}

/// Record that `stream` is a Transform (its init ran Transform's body).
pub(super) fn mark_transform_stream(stream: f64) {
    set_hidden_value(
        stream,
        hidden_transform_flag_key(),
        f64::from_bits(TAG_TRUE),
    );
}

pub(super) fn finish_transform_stream(stream: f64, callback: Option<f64>) -> bool {
    // A stream is ended twice when `end()` is repeated and when a pipeline both
    // flushes an ended source and hears its `'end'`; the flush runs once.
    if !has_truthy_hidden(stream, hidden_transform_finishing_key())
        && (has_truthy_hidden(stream, hidden_finish_scheduled_key())
            || has_truthy_hidden(stream, hidden_finish_emitted_key())
            || has_truthy_hidden(stream, hidden_writable_final_invoked_key()))
    {
        return false;
    }
    if transform_hidden_flush(stream).is_none()
        && let Some(hooks) = super::native_hooks::hooks_of(stream)
    {
        if has_truthy_hidden(stream, hidden_transform_finishing_key()) {
            return true;
        }
        set_hidden_value(
            stream,
            hidden_transform_finishing_key(),
            f64::from_bits(TAG_TRUE),
        );
        // node's `ending`: the readable side stays open for the Final
        // step's output, so only the writable side's visible flags move.
        set_visible_writable_ended(stream, true);
        set_visible_writable(stream, false);
        super::native_hooks::begin_final(stream, hooks, callback);
        return true;
    }
    let Some(flush) = transform_hidden_flush(stream) else {
        return false;
    };
    if has_truthy_hidden(stream, hidden_transform_finishing_key()) {
        return true;
    }
    set_hidden_value(
        stream,
        hidden_transform_finishing_key(),
        f64::from_bits(TAG_TRUE),
    );
    let deferred = super::native_hooks::hooks_of(stream)
        .is_some_and(|h| h.timing == super::native_hooks::StepTiming::DEFERRED);
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let flush = scope.root_nanbox_f64(flush);
    let callback = scope.root_nanbox_f64(callback.unwrap_or(f64::from_bits(TAG_UNDEFINED)));
    if deferred {
        set_visible_writable_ended(stream.get_nanbox_f64(), true);
        set_visible_writable(stream.get_nanbox_f64(), false);
        schedule_writable_finish(
            stream.get_nanbox_f64(),
            is_callable_value(callback.get_nanbox_f64()).then_some(callback.get_nanbox_f64()),
        );
    } else {
        // Kept on the stream, where `destroy()` finds it (`error_buffer`).
        set_pending_writable_finish_callback(
            stream.get_nanbox_f64(),
            Some(callback.get_nanbox_f64()),
        );
    }
    let cb = js_closure_alloc(crate::fn_info!(transform_flush_callback, 2), 1);
    js_closure_set_capture_f64(cb, 0, stream.get_nanbox_f64());
    let cb_value = f64::from_bits(JSValue::pointer(cb as *const u8).bits());
    super::write_state::set_writable_sync(stream.get_nanbox_f64(), true);
    unsafe {
        let _ = crate::closure::native_call_value_this(
            flush.get_nanbox_f64(),
            crate::closure::JsThis::from_f64(stream.get_nanbox_f64()),
            [cb_value].as_ptr(),
            1,
        );
    }
    super::write_state::set_writable_sync(stream.get_nanbox_f64(), false);
    true
}

pub(super) fn writable_corked_count(value: f64) -> f64 {
    get_hidden_value(value, hidden_writable_corked_key()).unwrap_or(0.0)
}

pub(super) fn writable_length(value: f64) -> f64 {
    get_hidden_value(value, hidden_writable_length_key()).unwrap_or(0.0)
}

pub(super) fn set_writable_length(stream: f64, len: f64) {
    if get_hidden_value(stream, hidden_writable_flag_key()).is_some() {
        let len = len.max(0.0);
        set_hidden_value(stream, hidden_writable_length_key(), len);
    }
}

pub(super) fn add_writable_length(stream: f64, len: f64) {
    if len > 0.0 {
        set_writable_length(stream, writable_length(stream) + len);
    }
}

pub(super) fn subtract_writable_length(stream: f64, len: f64) {
    if len > 0.0 {
        set_writable_length(stream, writable_length(stream) - len);
    }
}

pub(super) fn writable_need_drain_raw(stream: f64) -> bool {
    has_truthy_hidden(stream, hidden_writable_need_drain_key())
}

pub(super) fn writable_need_drain(stream: f64) -> bool {
    writable_need_drain_raw(stream)
        && !stream_hidden_ended(stream)
        && !has_truthy_hidden(stream, Slot::Destroyed)
}

pub(super) fn set_writable_need_drain(stream: f64, need_drain: bool) {
    if get_hidden_value(stream, hidden_writable_flag_key()).is_some() {
        let value = if need_drain { TAG_TRUE } else { TAG_FALSE };
        set_hidden_value(
            stream,
            hidden_writable_need_drain_key(),
            f64::from_bits(value),
        );
    }
}

pub(super) fn set_writable_corked_count(stream: f64, count: f64) {
    if get_hidden_value(stream, hidden_writable_flag_key()).is_some() {
        let count = count.max(0.0);
        set_hidden_value(stream, hidden_writable_corked_key(), count);
    }
}

pub(super) fn buffered_writable_writes(stream: f64) -> Option<f64> {
    get_hidden_value(stream, hidden_writable_buffered_key())
}

pub(super) fn buffer_writable_write(stream: f64, chunk: f64, enc: f64, len: f64, callback: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let record = scope.root_nanbox_f64_slice(&[chunk, enc, len, callback]);
    let buffered = buffered_writable_writes(stream.get_nanbox_f64())
        .unwrap_or_else(|| box_pointer(crate::array::js_array_alloc(0) as *const u8));
    let mut arr = raw_ptr_from_value(buffered) as *mut crate::array::ArrayHeader;
    // The push roots its receiver and the value before it can grow.
    for value in &record {
        arr = crate::array::js_array_queue_push(arr, value.get_nanbox_f64());
    }
    set_hidden_value(
        stream.get_nanbox_f64(),
        hidden_writable_buffered_key(),
        box_pointer(arr as *const u8),
    );
}

pub(super) fn writev_record_chunk(chunk: f64, enc: f64) -> (f64, f64) {
    if JSValue::from_bits(chunk.to_bits()).is_any_string() {
        (chunk, enc)
    } else {
        let raw = raw_ptr_from_value(chunk);
        if raw >= 0x10000 && crate::buffer::is_registered_buffer(raw) {
            (chunk, literal_string_value(b"buffer"))
        } else {
            (chunk, enc)
        }
    }
}

pub(super) fn build_writev_chunks(records: f64, len: u32) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let records = scope.root_nanbox_f64(records);
    let at = |i: u32| {
        let records = raw_ptr_from_value(records.get_nanbox_f64());
        crate::array::js_array_get_f64(records as *const crate::array::ArrayHeader, i)
    };
    // Allocated at its full length, so no push moves it.
    let chunks = box_pointer(crate::array::js_array_alloc(len / 4) as *const u8);
    let chunks = scope.root_nanbox_f64(chunks);
    let mut i = 0;
    while i < len {
        let (chunk, encoding) = writev_record_chunk(at(i), at(i + 1));
        let chunk = scope.root_nanbox_f64(chunk);
        let encoding = scope.root_nanbox_f64(encoding);
        let record = box_pointer(crate::object::js_object_alloc(0, 2) as *const u8);
        let record = scope.root_nanbox_f64(record);
        for (name, value) in [(&b"chunk"[..], &chunk), (&b"encoding"[..], &encoding)] {
            let key = hidden_key(name);
            let record = raw_ptr_from_value(record.get_nanbox_f64()) as *mut ObjectHeader;
            js_object_set_field_by_name(record, key, value.get_nanbox_f64());
        }
        let list = raw_ptr_from_value(chunks.get_nanbox_f64()) as *mut crate::array::ArrayHeader;
        crate::array::js_array_push_f64(list, record.get_nanbox_f64());
        i += 4;
    }
    chunks.get_nanbox_f64()
}

fn option_hook(
    opts: &RuntimeHandle<'_>,
    key: crate::runtime_state_key::NamedStateKey,
) -> Option<f64> {
    if !is_callable_value(key.read_value(opts.get_nanbox_f64())) {
        return None;
    }
    Some(key.read_value(opts.get_nanbox_f64()))
}
/// The second Get of the constructor option `read`, rooted across the
/// public setter. The callable test in `option_hook` applies to the first Get.
pub(super) struct ReadOption<'scope>(RuntimeHandle<'scope>);

pub(super) fn read_callback_from_options<'scope>(
    scope: &'scope crate::gc::RuntimeHandleScope,
    opts: &RuntimeHandle<'_>,
) -> Option<ReadOption<'scope>> {
    option_hook(opts, crate::runtime_state_key!(b"read"))
        .map(|value| ReadOption(scope.root_nanbox_f64(value)))
}

impl ReadOption<'_> {
    pub(super) fn install(self, stream: &RuntimeHandle<'_>) {
        super::constructors::birth::stream_birth_field!(
            stream.get_nanbox_f64(),
            crate::runtime_state_key!(b"_read"),
            self.0.get_nanbox_f64()
        );
        set_hidden_value(
            stream.get_nanbox_f64(),
            hidden_read_key(),
            self.0.get_nanbox_f64(),
        );
    }
}
pub(super) fn write_callback_from_options(opts: &RuntimeHandle<'_>) -> Option<f64> {
    option_hook(opts, crate::runtime_state_key!(b"write"))
}
pub(super) fn writev_callback_from_options(opts: &RuntimeHandle<'_>) -> Option<f64> {
    option_hook(opts, crate::runtime_state_key!(b"writev"))
}
pub(super) fn transform_callback_from_options(opts: &RuntimeHandle<'_>) -> Option<f64> {
    option_hook(opts, crate::runtime_state_key!(b"transform"))
}
pub(super) fn transform_flush_from_options(opts: &RuntimeHandle<'_>) -> Option<f64> {
    option_hook(opts, crate::runtime_state_key!(b"flush"))
}
pub(super) fn construct_callback_from_options(opts: &RuntimeHandle<'_>) -> Option<f64> {
    option_hook(opts, crate::runtime_state_key!(b"construct"))
}
pub(super) fn destroy_callback_from_options(opts: &RuntimeHandle<'_>) -> Option<f64> {
    option_hook(opts, crate::runtime_state_key!(b"destroy"))
}
pub(super) fn final_callback_from_options(opts: &RuntimeHandle<'_>) -> Option<f64> {
    option_hook(opts, crate::runtime_state_key!(b"final"))
}

pub(super) fn install_common_lifecycle_callbacks(
    stream: &RuntimeHandle<'_>,
    opts: &RuntimeHandle<'_>,
    how: super::constructors::StreamInit,
) {
    if let Some(destroy) = destroy_callback_from_options(opts) {
        let scope = crate::gc::RuntimeHandleScope::new();
        let destroy = scope.root_nanbox_f64(destroy);
        super::constructors::birth::stream_birth_field!(
            stream.get_nanbox_f64(),
            crate::runtime_state_key!(b"_destroy"),
            destroy.get_nanbox_f64()
        );
        set_hidden_value(
            stream.get_nanbox_f64(),
            STREAM_DESTROY_KEY,
            destroy.get_nanbox_f64(),
        );
    } else if how == super::constructors::StreamInit::Subclass {
        // node's `destroy()` calls `this._destroy(err, cb)`: a subclass's own
        // (IncomingMessage's, a program class's) is the hook when no option
        // gave one.
        let own = crate::runtime_state_key!(b"_destroy").read_value(stream.get_nanbox_f64());
        if let Some(destroy) = super::user_hook_value(own) {
            set_hidden_value(stream.get_nanbox_f64(), STREAM_DESTROY_KEY, destroy);
        }
    }
}

pub(super) fn install_writable_lifecycle_callbacks(
    stream: &RuntimeHandle<'_>,
    opts: &RuntimeHandle<'_>,
) {
    if let Some(final_callback) = final_callback_from_options(opts) {
        let scope = crate::gc::RuntimeHandleScope::new();
        let final_callback = scope.root_nanbox_f64(final_callback);
        super::constructors::birth::stream_birth_field!(
            stream.get_nanbox_f64(),
            crate::runtime_state_key!(b"_final"),
            final_callback.get_nanbox_f64()
        );
        set_hidden_value(
            stream.get_nanbox_f64(),
            hidden_writable_final_key(),
            final_callback.get_nanbox_f64(),
        );
        set_hidden_value(
            stream.get_nanbox_f64(),
            hidden_writable_final_invoked_key(),
            f64::from_bits(TAG_FALSE),
        );
        set_hidden_value(
            stream.get_nanbox_f64(),
            hidden_writable_final_pending_key(),
            f64::from_bits(TAG_FALSE),
        );
    }
}

pub(super) fn invoke_construct_callback(
    stream: &RuntimeHandle<'_>,
    opts: &RuntimeHandle<'_>,
    birth: Option<super::constructors::birth_memo::Input>,
) {
    if let Some(construct) = construct_callback_from_options(opts) {
        super::constructors::birth::stream_birth_field!(
            stream.get_nanbox_f64(),
            crate::runtime_state_key!(b"_construct"),
            construct
        );
    }
    init_abort_signal_state(stream, opts);
    init_event_emitter_state_with_presence(stream.get_nanbox_f64(), birth);
    init_event_emitter_capture(stream.get_nanbox_f64(), opts.get_nanbox_f64());
    if !is_callable_value(
        crate::runtime_state_key!(b"_construct").read_value(stream.get_nanbox_f64()),
    ) {
        return;
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let event = scope.root_nanbox_f64(unsafe {
        crate::symbol::js_symbol_new(literal_string_value(b"kConstruct"))
    });
    set_hidden_value(
        stream.get_nanbox_f64(),
        Slot::ConstructEvent,
        event.get_nanbox_f64(),
    );
    set_hidden_value(
        stream.get_nanbox_f64(),
        Slot::ConstructPending,
        f64::from_bits(TAG_TRUE),
    );
    let ready = scope.root_raw_mut_ptr(js_closure_alloc(crate::fn_info!(construct_ready, 0), 1));
    ready.with_mut_ptr::<ClosureHeader, _>(|c| {
        js_closure_set_capture_f64(c, 0, stream.get_nanbox_f64())
    });
    ns_once2(
        std::ptr::null(),
        crate::closure::JsThis::from_f64(stream.get_nanbox_f64()),
        event.get_nanbox_f64(),
        ready.with_mut_ptr::<ClosureHeader, _>(|r| box_pointer(r.cast())),
    );
    let tick = js_closure_alloc(crate::fn_info!(construct_tick, 0), 1);
    js_closure_set_capture_f64(tick, 0, stream.get_nanbox_f64());
    crate::builtins::js_queue_next_tick(tick as i64);
}
extern "C" fn construct_ready(c: *const ClosureHeader, _: crate::closure::JsThis) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(js_closure_get_capture_f64(c, 0));
    set_hidden_value(
        stream.get_nanbox_f64(),
        Slot::ConstructPending,
        f64::from_bits(TAG_FALSE),
    );
    if get_hidden_value(stream.get_nanbox_f64(), Slot::WritableFlag).is_some() {
        super::write_state::clear_buffer(stream.get_nanbox_f64());
        schedule_pending_writable_finish_if_ready(stream.get_nanbox_f64());
    }
    // The existing read marker distinguishes a deferred request (false)
    // from a read already invoked (true). Scheduling ticks may have cleared
    // their flags while construction was pending.
    let requested = get_hidden_value(stream.get_nanbox_f64(), hidden_read_invoked_key())
        .is_some_and(|v| v.to_bits() == TAG_FALSE);
    if requested {
        set_hidden_value(
            stream.get_nanbox_f64(),
            hidden_read_invoked_key(),
            f64::from_bits(TAG_UNDEFINED),
        );
    }
    if requested
        || has_truthy_hidden(stream.get_nanbox_f64(), Slot::ReadableResumeScheduled)
        || has_truthy_hidden(stream.get_nanbox_f64(), Slot::ReadableScheduled)
    {
        invoke_read_once(stream.get_nanbox_f64());
    }
    f64::from_bits(TAG_UNDEFINED)
}
extern "C" fn construct_tick(c: *const ClosureHeader, _: crate::closure::JsThis) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(js_closure_get_capture_f64(c, 0));
    let construct = scope.root_nanbox_f64(
        crate::runtime_state_key!(b"_construct").read_value(stream.get_nanbox_f64()),
    );
    let cb = js_closure_alloc(crate::fn_info!(ns_construct_callback_done, 1), 1);
    js_closure_set_capture_f64(cb, 0, stream.get_nanbox_f64());
    unsafe {
        crate::closure::native_call_value_this(
            construct.get_nanbox_f64(),
            crate::closure::JsThis::from_f64(stream.get_nanbox_f64()),
            [box_pointer(cb.cast())].as_ptr(),
            1,
        );
    }
    f64::from_bits(TAG_UNDEFINED)
}

pub(super) fn invoke_read_once(stream: f64) {
    invoke_read_once_inner(stream, true);
}

/// Like [`invoke_read_once`] but never synthesizes the default `_read`
/// (`ERR_METHOD_NOT_IMPLEMENTED`) error for a bare `Readable`. Passive probes
/// such as `finished()` must observe a stream's state without destroying it —
/// in Node, attaching `finished()` listeners does not call `_read`. Triggering
/// the default error here destroyed an idle stream before a later
/// `destroy(err)` could run, so `finished()` rejected with the default read
/// error instead of the caller's error (#2441 regression / #2462).
pub(super) fn probe_read_once(stream: f64) {
    invoke_read_once_inner(stream, false);
}

/// The `_read` implementation Node would call. `Readable.prototype.read`
/// calls `this._read(n)` at read time, so the method is resolved when the
/// stream is read, not when it was constructed. Node turns `options.read`
/// into an own `_read`; Perry keeps it in the hidden read slot. Precedence:
/// an own `_read` assigned after the constructor ran (`this._read = fn` in a
/// `Readable.call(this)` subclass, as light-my-request's `Request` does),
/// then `options.read`, then a `_read` on the prototype chain.
pub(super) fn has_read_hook(stream: f64) -> bool {
    resolve_read_callback(stream).is_some()
}

pub(super) fn resolve_read_callback(stream: f64) -> Option<f64> {
    let own = crate::object::js_object_get_own_field_or_undef(stream, b"_read".as_ptr(), 5);
    if is_callable_value(own) {
        return Some(own);
    }
    let addr = raw_ptr_from_value(stream) as usize;
    if crate::object::get_accessor_descriptor(addr, "_read").is_some() {
        return Some(crate::runtime_state_key!(b"_read").read_value(stream))
            .filter(|read| is_callable_value(*read));
    }
    if let Some(read) = get_hidden_value(stream, hidden_read_key()) {
        return Some(read);
    }
    // The prototypes' `_read` is a builtin, not a user hook: a stream without
    // one takes the default read below.
    get_hidden_value(stream, crate::runtime_state_key!(b"_read"))
        .filter(|v| super::user_hook_value(*v).is_some())
}

fn invoke_read_once_inner(stream: f64, emit_default_error: bool) {
    if has_truthy_hidden(stream, Slot::ConstructPending) {
        if emit_default_error {
            set_hidden_value(stream, hidden_read_invoked_key(), f64::from_bits(TAG_FALSE));
        }
        return;
    }

    // node's `read()`: no `_read` while one is in flight (cleared by its
    // `push()`), after EOF, or once destroyed. It is not looked up then
    // either, so a stream with none raises no not-implemented error.
    if get_hidden_value(stream, hidden_read_invoked_key()).is_some()
        || stream_hidden_ended(stream)
        || stream_destroyed(stream)
    {
        return;
    }
    let Some(read) = resolve_read_callback(stream) else {
        if emit_default_error {
            maybe_emit_default_read_error(stream);
        }
        return;
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let read = scope.root_nanbox_f64(read);
    let s = &stream;
    set_hidden_value(
        s.get_nanbox_f64(),
        hidden_read_invoked_key(),
        f64::from_bits(TAG_TRUE),
    );
    let size = get_hidden_value(s.get_nanbox_f64(), hidden_hwm_key())
        .unwrap_or_else(|| default_hwm(false));
    set_hidden_value(
        s.get_nanbox_f64(),
        Slot::ReadableSync,
        f64::from_bits(TAG_TRUE),
    );
    super::steps::call_read(s, read.get_nanbox_f64(), size);
}

pub(super) fn maybe_emit_default_read_error(stream: f64) {
    if !has_truthy_hidden(stream, hidden_default_read_error_key())
        || readable_chunks_nonempty(stream)
        || stream_hidden_ended(stream)
        || stream_destroyed(stream)
        || get_hidden_value(stream, hidden_read_invoked_key()).is_some()
    {
        return;
    }
    set_hidden_value(stream, hidden_read_invoked_key(), f64::from_bits(TAG_TRUE));
    destroy_stream(stream, readable_default_read_error());
}

/// Test helper: make `stream` behave like a manually-driven Readable that was
/// constructed with a (no-op) `_read`. #2441 made a *bare* Readable (one with
/// no `_read`) raise `ERR_METHOD_NOT_IMPLEMENTED` and self-destroy on the first
/// read — which is Node-correct (Node requires a `_read`). Tests that drive a
/// stream purely via `push()` clear that marker so they exercise their intended
/// push/flow/end lifecycle without tripping the error, exactly as real code
/// would by passing `{ read() {} }` to the constructor.
#[cfg(test)]
pub(crate) fn test_install_manual_read(stream: f64) {
    set_hidden_value(
        stream,
        hidden_default_read_error_key(),
        f64::from_bits(TAG_FALSE),
    );
}

pub(super) fn is_single_chunk_value(value: f64) -> bool {
    let jsval = JSValue::from_bits(value.to_bits());
    if jsval.is_any_string() {
        return true;
    }
    let raw = raw_ptr_from_value(value);
    raw >= 0x10000 && crate::buffer::is_registered_buffer(raw)
}

pub(super) fn is_non_iterable_primitive_for_readable_from(value: f64) -> bool {
    let jsval = JSValue::from_bits(value.to_bits());
    (jsval.is_number() || jsval.is_bool()) && !jsval.is_any_string()
}

pub(super) fn is_invalid_readable_from_input(value: f64) -> bool {
    matches!(value.to_bits(), TAG_NULL | TAG_UNDEFINED)
        || is_non_iterable_primitive_for_readable_from(value)
        || is_callable_value(value)
        || crate::promise::js_value_is_promise(value) != 0
}

pub(super) fn uint8array_byte_chunks(raw: usize) -> f64 {
    // Resolve the B1 view before any JS allocation. This legacy conversion
    // produces scalar byte chunks, so its source copy cannot borrow across
    // allocation of those array entries.
    let bytes = crate::buffer::bytes::no_gc(|scope| {
        crate::buffer::bytes::bytes(box_pointer(raw as *const u8), scope)
            .map(|bytes| bytes.to_vec())
            .unwrap_or_default()
    });
    let scope = crate::gc::RuntimeHandleScope::new();
    let out = scope.root_raw_mut_ptr(crate::array::js_array_alloc(bytes.len() as u32));
    for byte in bytes {
        let grown = out.with_mut_ptr(|arr| crate::array::js_array_push_f64(arr, byte as f64));
        out.set_raw_mut_ptr(grown);
    }
    out.with_const_ptr(box_pointer)
}

fn typed_uint8array_byte_chunks(raw: usize) -> Option<f64> {
    if crate::typedarray_hook_slots::lookup_typed_array_kind(raw)
        != Some(crate::typedarray_hook_slots::KIND_UINT8)
    {
        return None;
    }
    Some(uint8array_byte_chunks(raw))
}

pub(super) fn collection_iterable_chunks(raw: usize) -> Option<f64> {
    if raw < 0x10000 {
        return None;
    }
    if crate::set::is_registered_set(raw) {
        let chunks = crate::set::js_set_to_array(raw as *const crate::set::SetHeader);
        return Some(box_pointer(chunks as *const u8));
    }
    if crate::map::is_registered_map(raw) {
        let chunks = crate::map::js_map_entries(raw as *const crate::map::MapHeader);
        return Some(box_pointer(chunks as *const u8));
    }
    None
}

pub(super) struct NormalizedReadableInput {
    pub chunks: f64,
    pub source_iterator: Option<f64>,
    pub is_async: bool,
}

/// An array is the buffer of its stream as it is, unless reading an item can
/// fail or has to wait: those are read one by one.
fn normalized_readable_chunks(chunks: f64) -> NormalizedReadableInput {
    let items = raw_ptr_from_value(chunks) as *const crate::array::ArrayHeader;
    let reads_alone = |i| {
        let item = crate::array::js_array_get_f64(items, i);
        item.to_bits() == TAG_NULL || crate::promise::js_value_is_promise(item) != 0
    };
    if is_array_like_value(chunks) && (0..crate::array::js_array_length(items)).any(reads_alone) {
        return normalized_live_iterator(crate::symbol::js_get_iterator(chunks), false);
    }
    NormalizedReadableInput {
        chunks,
        source_iterator: None,
        is_async: false,
    }
}

pub(super) fn normalize_readable_input(iterable: f64) -> NormalizedReadableInput {
    let scope = crate::gc::RuntimeHandleScope::new();
    let iterable = scope.root_nanbox_f64(iterable);
    let value = &iterable;
    if let Some(source_iterator) = async_iterator::held_readable_iterator(value.get_nanbox_f64()) {
        return normalized_live_iterator(source_iterator, true);
    }
    let raw = raw_ptr_from_value(value.get_nanbox_f64());
    if raw >= 0x10000
        && crate::buffer::is_registered_buffer(raw)
        && crate::buffer::is_uint8array_buffer(raw)
        && !crate::buffer::is_array_buffer(raw)
    {
        return normalized_readable_chunks(uint8array_byte_chunks(raw));
    }
    if let Some(chunks) = typed_uint8array_byte_chunks(raw) {
        return normalized_readable_chunks(chunks);
    }
    if let Some(chunks) = collection_iterable_chunks(raw) {
        return normalized_readable_chunks(chunks);
    }
    if raw >= 0x10000
        && let Some(chunks) = unsafe {
            crate::object::arguments_object_to_array(raw as *const crate::object::ObjectHeader)
        }
    {
        return normalized_readable_chunks(box_pointer(chunks as *const u8));
    }
    if is_array_like_value(value.get_nanbox_f64()) {
        // #11827: the stream shifts chunks off its queue as they are read;
        // Node only iterates the caller's array, so queue a copy of it.
        let copy =
            crate::array::js_array_slice(raw as *const crate::array::ArrayHeader, 0, i32::MAX);
        return normalized_readable_chunks(box_pointer(copy as *const u8));
    }
    if is_single_chunk_value(value.get_nanbox_f64()) {
        let arr = crate::array::js_array_alloc(1);
        let arr = crate::array::js_array_push_f64(arr, value.get_nanbox_f64());
        return normalized_readable_chunks(box_pointer(arr as *const u8));
    }
    if let Some(source_iterator) = crate::array::call_symbol_async_iterator(value.get_nanbox_f64())
    {
        return normalized_live_iterator(source_iterator, true);
    }
    #[cfg(test)]
    if super::native_hooks::stream_sabotage("eager_iterator_from") {
        let source = crate::symbol::js_get_iterator(value.get_nanbox_f64());
        return NormalizedReadableInput {
            chunks: box_pointer(crate::array::js_iterator_to_array(source).cast()),
            source_iterator: Some(source),
            is_async: false,
        };
    }
    // A Readable drives next() only as its readable credit permits. Draining
    // generators into an array here bypasses backpressure and leaves their
    // results in the eager iterator helper across moving collections.
    if crate::array::has_iterator_next(value.get_nanbox_f64()) {
        return normalized_live_iterator(value.get_nanbox_f64(), false);
    }
    let source_iterator =
        scope.root_nanbox_f64(crate::symbol::js_get_iterator(value.get_nanbox_f64()));
    if crate::array::has_iterator_next(source_iterator.get_nanbox_f64()) {
        return normalized_live_iterator(source_iterator.get_nanbox_f64(), false);
    }

    let arr = crate::array::js_array_alloc(1);
    normalized_readable_chunks(box_pointer(arr as *const u8))
}

pub(super) fn normalized_live_iterator(
    source_iterator: f64,
    is_async: bool,
) -> NormalizedReadableInput {
    let scope = crate::gc::RuntimeHandleScope::new();
    let source_iterator = scope.root_nanbox_f64(source_iterator);
    let chunks = box_pointer(crate::array::js_array_alloc(0) as *const u8);
    NormalizedReadableInput {
        chunks,
        source_iterator: Some(source_iterator.get_nanbox_f64()),
        is_async,
    }
}

pub(super) fn initialize_readable_from_buffered_length(readable: f64, chunks: f64) {
    let mut values = Vec::new();
    push_chunk_values(chunks, &mut values, 0);
    let length = if readable_object_mode(readable) {
        values.len() as f64
    } else {
        let mut bytes = Vec::new();
        for value in values {
            append_chunk_bytes(value, &mut bytes, 0);
        }
        bytes.len() as f64
    };
    set_hidden_value(readable, hidden_buffered_key(), length);
    set_hidden_value(readable, StateData::ReadableBuffered, length);
}

pub(super) fn readable_from_options(opts: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let opts = scope.root_nanbox_f64(opts);
    let merged = scope.root_nanbox_f64(box_pointer(crate::object::js_object_alloc_plain(2).cast()));
    crate::runtime_state_key!(b"objectMode")
        .write_value(merged.get_nanbox_f64(), f64::from_bits(TAG_TRUE));
    crate::runtime_state_key!(b"highWaterMark").write_value(merged.get_nanbox_f64(), 1.0);
    unsafe {
        crate::object::js_object_assign_one(merged.get_nanbox_f64(), opts.get_nanbox_f64());
    }
    merged.get_nanbox_f64()
}

pub(super) fn append_string_bytes(value: f64, out: &mut Vec<u8>) {
    let ptr = crate::value::js_get_string_pointer_unified(value) as *const crate::StringHeader;
    append_string_ptr_bytes(ptr, out);
}

pub(super) fn append_string_ptr_bytes(ptr: *const crate::StringHeader, out: &mut Vec<u8>) {
    if ptr.is_null() || (ptr as usize) < 0x10000 {
        return;
    }
    unsafe {
        let len = (*ptr).byte_len as usize;
        let data = (ptr as *const u8).add(std::mem::size_of::<crate::StringHeader>());
        out.extend_from_slice(std::slice::from_raw_parts(data, len));
    }
}

pub(super) fn append_buffer_bytes(raw: usize, out: &mut Vec<u8>) {
    if raw < 0x10000 || !crate::buffer::is_registered_buffer(raw) {
        return;
    }
    crate::buffer::bytes::no_gc(|scope| {
        let value = box_pointer(raw as *const u8);
        if let Ok(bytes) = crate::buffer::bytes::bytes(value, scope) {
            out.extend_from_slice(bytes);
        }
    });
}

pub(super) fn append_array_chunks(raw: usize, out: &mut Vec<u8>, depth: u8) {
    if raw < 0x10000 {
        return;
    }
    let arr = raw as *const crate::array::ArrayHeader;
    let len = crate::array::js_array_length(arr);
    for i in 0..len {
        let chunk = crate::array::js_array_get_f64(arr, i);
        append_chunk_bytes(chunk, out, depth + 1);
    }
}

pub(super) fn append_chunk_bytes(value: f64, out: &mut Vec<u8>, depth: u8) {
    if depth > 8 {
        return;
    }
    let jsval = JSValue::from_bits(value.to_bits());
    if jsval.is_any_string() {
        append_string_bytes(value, out);
        return;
    }
    if jsval.is_number() && value.is_finite() {
        let text = if value.fract() == 0.0 {
            (value as i64).to_string()
        } else {
            value.to_string()
        };
        out.extend_from_slice(text.as_bytes());
        return;
    }

    let raw = raw_ptr_from_value(value);
    if raw < 0x10000 {
        return;
    }
    if crate::buffer::is_registered_buffer(raw) {
        append_buffer_bytes(raw, out);
        return;
    }

    unsafe {
        match gc_type_for_ptr(raw) {
            Some(crate::gc_array_type_pat!() | crate::gc::GC_TYPE_LAZY_ARRAY) => {
                append_array_chunks(raw, out, depth);
            }
            Some(crate::gc_object_type_pat!()) => {
                if let Some(chunks) = readable_hidden_chunks(value) {
                    append_chunk_bytes(chunks, out, depth + 1);
                }
            }
            Some(crate::gc::GC_TYPE_STRING) => {
                append_string_ptr_bytes(raw as *const crate::StringHeader, out);
            }
            _ => {}
        }
    }
}

pub(super) fn push_chunk_values(value: f64, out: &mut Vec<f64>, depth: u8) {
    if depth > 8 {
        return;
    }
    if let Some(chunks) = readable_hidden_chunks(value) {
        push_chunk_values(chunks, out, depth + 1);
        return;
    }
    if is_array_like_value(value) {
        let raw = raw_ptr_from_value(value);
        if raw < 0x10000 {
            return;
        }
        let arr = raw as *const crate::array::ArrayHeader;
        let len = crate::array::js_array_length(arr);
        for i in 0..len {
            out.push(crate::array::js_array_get_f64(arr, i));
        }
        return;
    }
    if is_single_chunk_value(value) {
        out.push(value);
    }
}

/// Drain the chunk storage Perry attaches in `Readable.from(iterable)`.
pub fn js_node_stream_collect_bytes(stream: f64) -> Vec<u8> {
    js_node_stream_collect_bytes_result(stream).unwrap_or_default()
}

/// `_read` of `stream`, called with `read`, can collect: the stream after it.
fn stream_after_read(stream: f64, read: fn(f64)) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    read(stream.get_nanbox_f64());
    stream.get_nanbox_f64()
}

pub fn js_node_stream_collect_chunks_result(stream: f64) -> Option<Result<f64, f64>> {
    let stream = stream_after_read(stream, invoke_read_once);
    if let Some(err) = readable_hidden_error(stream) {
        return Some(Err(err));
    }
    if let Some(chunks) = readable_hidden_chunks(stream) {
        return Some(Ok(chunks));
    }
    if is_array_like_value(stream) {
        return Some(Ok(stream));
    }
    if is_single_chunk_value(stream) {
        let mut arr = crate::array::js_array_alloc(1);
        arr = crate::array::js_array_push_f64(arr, stream);
        return Some(Ok(box_pointer(arr as *const u8)));
    }
    if get_hidden_value(stream, hidden_read_key()).is_some() {
        let arr = crate::array::js_array_alloc(0);
        return Some(Ok(box_pointer(arr as *const u8)));
    }
    None
}

pub fn js_node_stream_collect_bytes_result(stream: f64) -> Result<Vec<u8>, f64> {
    let stream = stream_after_read(stream, invoke_read_once);
    if let Some(err) = readable_hidden_error(stream) {
        return Err(err);
    }
    let mut out = Vec::new();
    append_chunk_bytes(stream, &mut out, 0);
    if let Some(err) = readable_hidden_error(stream) {
        return Err(err);
    }
    Ok(out)
}

pub(crate) fn js_node_stream_hidden_error_after_read(stream: f64) -> Option<f64> {
    readable_hidden_error(stream_after_read(stream, probe_read_once))
}

pub(crate) fn js_node_stream_has_readable_side(stream: f64) -> bool {
    get_hidden_value(stream, hidden_readable_flag_key()).is_some()
}

pub(crate) fn js_node_stream_has_writable_side(stream: f64) -> bool {
    get_hidden_value(stream, hidden_writable_flag_key()).is_some()
}

#[cfg(test)]
pub(crate) fn js_node_stream_is_stub_ended_after_read(stream: f64) -> bool {
    stream_hidden_ended(stream_after_read(stream, probe_read_once))
}

#[cfg(test)]
pub(crate) fn test_set_hidden_error(stream: f64, err: f64) {
    set_hidden_value(stream, hidden_error_key(), err);
}

#[path = "node_stream_readwrite_chunks.rs"]
mod chunks;
pub(crate) use chunks::js_node_stream_readable_chunks_result;

#[path = "node_stream_pipe_dests.rs"]
mod pipe_dests;
pub(super) use pipe_dests::{
    add_pipe_destination, end_pipe_destinations, unpipe_all_destinations,
    write_chunk_to_pipe_destinations,
};

#[cfg(test)]
#[path = "node_stream_pipe_dests_gc_tests.rs"]
mod pipe_dests_gc_tests;

#[path = "node_stream_readwrite_tables.rs"]
mod tables;
pub(super) use tables::{emitter_methods, readable_methods, writable_methods};

#[path = "node_stream_finish.rs"]
mod finish;
pub(super) use finish::{
    join_pending_writable_finish_callback, pending_writable_finish_callback,
    schedule_pending_writable_finish_if_ready, schedule_writable_finish,
    schedule_writable_finish_then_transform_end, set_pending_writable_finish_callback,
    take_pending_writable_finish_callback,
};
