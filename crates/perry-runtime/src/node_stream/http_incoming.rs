//! node's `IncomingMessage.prototype` methods `_read`, `_destroy` and `_dump`,
//! each its own native function, and the server's finish-time check that
//! calls `_dump` (node's `resOnFinish`).
//!
//! A request born on its layout whose sealed prototype chain is unwritten
//! ([`pristine`]) has each own key in its layout slot and inherits exactly
//! the runtime's methods and accessors: the bodies read and store slots and
//! call the stream's own operations. Any other receiver runs node's body
//! through ordinary `[[Get]]`, `[[Set]]` and method calls, so a program's
//! replacement (on the prototype, on a subclass or on the instance) is the
//! one that runs.
use super::*;
use crate::object::ObjectHeader;
use crate::object::runtime_layouts::{emitter_slot, incoming_slot as s, readable_slot};

/// `receiver` as a request born on the IncomingMessage layout's keys whose
/// prototype is the sealed `IncomingMessage.prototype` with every prototype
/// of its chain unwritten since sealing. Each write to one of them (a store,
/// a define, a delete, a relink) sets its shadow bit, so this is also the
/// proof that every method and accessor the request inherits is the
/// runtime's own.
pub(crate) fn pristine(receiver: f64) -> Option<*mut ObjectHeader> {
    let obj = crate::object::field_get_set::runtime_read_site::object_receiver(receiver)?;
    // SAFETY: a live object header.
    unsafe {
        let layout = crate::node_stream::instance_birth::instance_layout(obj)?;
        if (*layout).layout_id != crate::object::runtime_layouts::INCOMING_MESSAGE::WORD {
            return None;
        }
        let proto = crate::object::shapes::object_prototype_word(obj);
        crate::node_stream::instance_birth::sealed_chain(f64::from_bits(proto), layout)
            .then_some(obj)
    }
}

/// Did node's IncomingMessage constructor initialize `receiver`? A deleted key,
/// a replaced prototype or a derived class leaves the answer as it is.
pub(super) fn is_incoming_message(receiver: f64) -> bool {
    has_truthy_hidden(receiver, Slot::HttpIncoming)
}

/// The word in `slot` of a [`pristine`] request (`undefined` for the hole).
///
/// # Safety
/// `obj` is a live request on the IncomingMessage layout.
unsafe fn slot(obj: *mut ObjectHeader, slot: u32) -> f64 {
    let bits = *((obj as *const u8).add(std::mem::size_of::<ObjectHeader>()) as *const u64)
        .add(slot as usize);
    f64::from_bits(if bits == crate::value::TAG_HOLE {
        TAG_UNDEFINED
    } else {
        bits
    })
}

/// Store a present plain data key of a [`pristine`] request.
///
/// # Safety
/// `obj` is a live request on the IncomingMessage layout holding `slot`.
unsafe fn set_slot(obj: *mut ObjectHeader, slot: u32, value: f64) {
    crate::object::store_object_field_slot(obj, slot as usize, value.to_bits());
}

fn truthy(value: f64) -> bool {
    crate::value::js_is_truthy(value) != 0
}

// The request layout's keys are written by its typed writer (`slot_value`).
use crate::object::node_http_prototypes::incoming_set as typed;
use crate::object::runtime_layouts::INCOMING_MESSAGE as im;
use crate::object::slot_value::Bool;

fn flag(on: bool) -> f64 {
    f64::from_bits(if on { TAG_TRUE } else { TAG_FALSE })
}

fn get(this: f64, name: &'static [u8]) -> f64 {
    // SAFETY: a live value and a static key.
    unsafe { crate::runtime_state_key::js_runtime_state_key_get(this, name.as_ptr(), name.len()) }
}

fn set(this: f64, name: &'static [u8], value: f64) {
    // SAFETY: as above.
    unsafe {
        crate::runtime_state_key::js_runtime_state_key_set(this, name.as_ptr(), name.len(), value)
    }
}

fn call(this: f64, name: &'static [u8], args: &[f64]) -> f64 {
    // SAFETY: as above; `args` outlives the call.
    unsafe {
        crate::runtime_state_key::js_runtime_state_key_call(
            this,
            name.as_ptr(),
            name.len(),
            args.as_ptr(),
            args.len(),
        )
    }
}

/// The end of node's `_dump`: `read(0)` on a complete, empty request, which
/// ends it without making it flow, and `resume()` on any other.
fn drain_or_resume(this: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(this);
    let r = || this.get_nanbox_f64();
    // Listener removal can replace any property or method read here. A request
    // that is still pristine, at EOF and with its own state view has only the
    // runtime's: its slots answer, and the runtime's operations run directly.
    // SAFETY: a pristine request; nothing here can collect.
    let own = pristine(r()).and_then(|obj| unsafe {
        let state = slot(obj, readable_slot::STATE);
        if !stream_hidden_ended(r()) || !state_view::is_view_of(state, r()) {
            return None;
        }
        let length = object_ptr_from_value(state)
            .and_then(|view| state_view::read_birth_data(view, StateData::ReadableBuffered))?;
        Some((slot(obj, s::COMPLETE), length))
    });
    let empty = match own {
        Some((complete, length)) => truthy(complete) && !stream_destroyed(r()) && length == 0.0,
        None => {
            truthy(get(r(), b"complete")) && !truthy(get(r(), b"destroyed")) && {
                let length = JSValue::from_bits(get(r(), b"readableLength").to_bits());
                length.is_number() && length.as_number() == 0.0
            }
        }
    };
    match (own.is_some(), empty) {
        (true, true) => schedule_readable_end_next_tick(r()),
        (true, false) => {
            flow_readable_stream(r());
        }
        (false, true) => {
            call(r(), b"read", &[0.0]);
        }
        (false, false) => {
            call(r(), b"resume", &[]);
        }
    }
}

/// A numeric handle receiver (an HTTP/2 compat request): the handle's own
/// dispatch by the captured name.
fn handle_receiver(this: crate::closure::JsThis) -> bool {
    JSValue::from_bits(this.as_f64().to_bits()).is_handle()
}

/// An unread request only needs to flow if it still has bytes to drain.
pub(crate) fn dump(receiver: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(receiver);
    let data = scope.root_nanbox_f64(literal_string_value(b"data"));
    if let Some(obj) = pristine(this.get_nanbox_f64()) {
        // SAFETY: a pristine request.
        unsafe {
            if truthy(slot(obj, s::DUMPED)) {
                return;
            }
            set_slot(obj, s::DUMPED, flag(true));
        }
        event_emitter::remove_all_stream_listeners(
            this.get_nanbox_f64(),
            data.get_nanbox_f64(),
            false,
        );
    } else {
        if truthy(get(this.get_nanbox_f64(), b"_dumped")) {
            return;
        }
        typed::<im::HI_ATOM_U_DUMPED>(this.get_nanbox_f64(), b"_dumped", Bool(true));
        call(
            this.get_nanbox_f64(),
            b"removeAllListeners",
            &[data.get_nanbox_f64()],
        );
    }
    drain_or_resume(this.get_nanbox_f64());
}

extern "C" fn im_dump(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    a: f64,
    b: f64,
    d: f64,
) -> f64 {
    if handle_receiver(this) {
        return crate::object::node_http_prototypes::js_node_http_method_fallback(
            closure, this, a, b, d,
        );
    }
    dump(this.as_f64());
    f64::from_bits(TAG_UNDEFINED)
}

/// perry-ext-http's `readStart(this.socket)`: a server request whose body is
/// still arriving restarts the read its full buffer stopped.
pub type HttpIncomingReadFn = unsafe extern "C" fn(socket: f64);
static HTTP_INCOMING_READ: std::sync::atomic::AtomicPtr<()> =
    std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());

/// # Safety
/// `f` stays callable for the life of the process.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_register_http_incoming_read_hook(f: HttpIncomingReadFn) {
    HTTP_INCOMING_READ.store(f as *mut (), std::sync::atomic::Ordering::Release);
}

fn read_start(receiver: f64) {
    let p = HTTP_INCOMING_READ.load(std::sync::atomic::Ordering::Acquire);
    if p.is_null() {
        return;
    }
    let socket = match pristine(receiver) {
        // SAFETY: a pristine request.
        Some(obj) => unsafe { slot(obj, s::SOCKET) },
        None => get(receiver, b"socket"),
    };
    // SAFETY: registered by perry-ext-http as an `HttpIncomingReadFn`.
    unsafe { std::mem::transmute::<*mut (), HttpIncomingReadFn>(p)(socket) };
}

/// node's `_read(n)`: the first read marks the message consumed, and every
/// read restarts the socket a full buffer stopped (`readStart`).
extern "C" fn im_read(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    a: f64,
    b: f64,
    d: f64,
) -> f64 {
    if handle_receiver(this) {
        return crate::object::node_http_prototypes::js_node_http_method_fallback(
            closure, this, a, b, d,
        );
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(this.as_f64());
    read_start(this.get_nanbox_f64());
    let (consuming, state) = match pristine(this.get_nanbox_f64()) {
        // SAFETY: a pristine request.
        Some(obj) => unsafe { (slot(obj, s::CONSUMING), None) },
        None => (get(this.get_nanbox_f64(), b"_consuming"), None::<f64>),
    };
    if truthy(consuming) {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let state = scope.root_nanbox_f64(state.unwrap_or_else(|| {
        match pristine(this.get_nanbox_f64()) {
            // SAFETY: a pristine request.
            Some(obj) => unsafe { slot(obj, readable_slot::STATE) },
            None => get(this.get_nanbox_f64(), b"_readableState"),
        }
    }));
    if JSValue::from_bits(state.get_nanbox_u64()).is_pointer() {
        set(state.get_nanbox_f64(), b"readingMore", flag(false));
    }
    match pristine(this.get_nanbox_f64()) {
        // SAFETY: a pristine request.
        Some(obj) => unsafe { set_slot(obj, s::CONSUMING, flag(true)) },
        None => typed::<im::HI_ATOM_U_CONSUMING>(this.get_nanbox_f64(), b"_consuming", Bool(true)),
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// node's `_destroy(err, cb)`: an incomplete message is aborted (`aborted`
/// set, `'aborted'` emitted). An aborted message destroys its live socket and
/// answers once `finished(socket)` does (the next tick, the socket being
/// destroyed). A message that is not aborted and gets no error calls `cb()` at
/// once; otherwise it answers on the next tick. That answer is node's
/// `onError`: the error goes to `cb` only when an `'error'` listener is
/// attached, else `cb()`.
extern "C" fn im_destroy(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    err: f64,
    cb: f64,
    d: f64,
) -> f64 {
    if handle_receiver(this) {
        return crate::object::node_http_prototypes::js_node_http_method_fallback(
            closure, this, err, cb, d,
        );
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(this.as_f64());
    let err = scope.root_nanbox_f64(err);
    let cb = scope.root_nanbox_f64(cb);
    let r = || this.get_nanbox_f64();
    // `!this.readableEnded || !this.complete`, in that order.
    let incomplete = match pristine(r()) {
        // SAFETY: a pristine request; `readableEnded` is Readable's getter.
        Some(obj) => {
            !has_truthy_hidden(r(), Slot::EndEmitted) || unsafe { !truthy(slot(obj, s::COMPLETE)) }
        }
        None => !truthy(get(r(), b"readableEnded")) || !truthy(get(r(), b"complete")),
    };
    if incomplete {
        abort(r());
    }
    // `this.socket && !this.socket.destroyed && this.aborted`: a pristine
    // request's own `socket` and `aborted` are data in their slots.
    let own = |slot_index: u32, name: &'static [u8]| match pristine(r()) {
        // SAFETY: a pristine request.
        Some(obj) => unsafe { slot(obj, slot_index) },
        None => get(r(), name),
    };
    let socket = scope.root_nanbox_f64(own(s::SOCKET, b"socket"));
    let has_socket = JSValue::from_bits(socket.get_nanbox_u64()).is_pointer();
    let live = || !truthy(get(socket.get_nanbox_f64(), b"destroyed"));
    // A pristine request's `aborted` is data, so reading it first is
    // unobservable and spares a completed request the socket's getter.
    let abort_socket = if pristine(r()).is_some() {
        has_socket && truthy(own(s::ABORTED, b"aborted")) && live()
    } else {
        has_socket && live() && truthy(own(s::ABORTED, b"aborted"))
    };
    if abort_socket {
        call(socket.get_nanbox_f64(), b"destroy", &[err.get_nanbox_f64()]);
        // `finished(socket, ...)` on a destroyed socket: its callback runs on
        // the next tick, with `'error'` swallowed meanwhile (eos's `nop`).
        let nop = scope.root_nanbox_f64(boxed_closure(js_closure_alloc(
            crate::fn_info!(im_destroy_nop, 0),
            0,
        )));
        let event = scope.root_nanbox_f64(literal_string_value(b"error"));
        call(
            socket.get_nanbox_f64(),
            b"on",
            &[event.get_nanbox_f64(), nop.get_nanbox_f64()],
        );
        let tick = destroy_tick(
            crate::fn_info!(im_destroy_socket_finished, 0),
            &[
                r(),
                err.get_nanbox_f64(),
                cb.get_nanbox_f64(),
                socket.get_nanbox_f64(),
            ],
        );
        crate::builtins::js_queue_next_tick(tick as i64);
    } else if matches!(err.get_nanbox_u64(), TAG_UNDEFINED | TAG_NULL)
        && !truthy(own(s::ABORTED, b"aborted"))
    {
        // Destroyed cleanly: 'close' still comes on a later tick.
        crate::object::property_ops::common::call_with_this_and_args(
            cb.get_nanbox_f64(),
            f64::from_bits(TAG_UNDEFINED),
            &[],
        );
    } else {
        let tick = destroy_tick(
            crate::fn_info!(im_destroy_on_error, 0),
            &[r(), err.get_nanbox_f64(), cb.get_nanbox_f64()],
        );
        crate::builtins::js_queue_next_tick(tick as i64);
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// [`im_destroy`] without an error for a complete request that emitted 'end':
/// all it does is call back at once. `false`, having done nothing, when
/// `destroy` is another function or the request is not as born.
pub(super) fn destroy_if_finished(receiver: f64, destroy: f64) -> bool {
    let own = crate::closure::closure_info(raw_ptr_from_value(destroy) as *const ClosureHeader)
        .is_some_and(|info| std::ptr::eq(info, &IM_DESTROY_INFO));
    let Some(obj) = pristine(receiver).filter(|_| own) else {
        return false;
    };
    // SAFETY: a pristine request.
    let (complete, aborted) = unsafe { (slot(obj, s::COMPLETE), slot(obj, s::ABORTED)) };
    if !truthy(complete) || truthy(aborted) || !has_truthy_hidden(receiver, Slot::EndEmitted) {
        return false;
    }
    destroy_state::destroyed_without_error(receiver);
    true
}

fn boxed_closure(c: *mut ClosureHeader) -> f64 {
    f64::from_bits(JSValue::pointer(c as *const u8).bits())
}

/// A tick closure carrying `values` (rooted across its allocation).
fn destroy_tick(info: *const crate::closure::JsFunctionInfo, values: &[f64]) -> *mut ClosureHeader {
    let scope = crate::gc::RuntimeHandleScope::new();
    let rooted: crate::gc::RootedSlice<'_> =
        values.iter().map(|v| scope.root_nanbox_f64(*v)).collect();
    let tick = js_closure_alloc(info, rooted.len() as u32);
    for (i, v) in rooted.iter().enumerate() {
        js_closure_set_capture_f64(tick, i as u32, v.get_nanbox_f64());
    }
    tick
}

extern "C" fn im_destroy_nop(_c: *const ClosureHeader, _this: crate::closure::JsThis) -> f64 {
    f64::from_bits(TAG_UNDEFINED)
}

/// eos's callback: `e` (the socket's error; a premature close is none), then
/// `process.nextTick(onError, this, e || err, cb)`.
extern "C" fn im_destroy_socket_finished(
    c: *const ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(js_closure_get_capture_f64(c, 0));
    let err = scope.root_nanbox_f64(js_closure_get_capture_f64(c, 1));
    let cb = scope.root_nanbox_f64(js_closure_get_capture_f64(c, 2));
    let socket = js_closure_get_capture_f64(c, 3);
    let errored = scope.root_nanbox_f64(get(socket, b"errored"));
    let e = if truthy(errored.get_nanbox_f64()) {
        errored.get_nanbox_f64()
    } else {
        err.get_nanbox_f64()
    };
    let tick = destroy_tick(
        crate::fn_info!(im_destroy_on_error, 0),
        &[this.get_nanbox_f64(), e, cb.get_nanbox_f64()],
    );
    crate::builtins::js_queue_next_tick(tick as i64);
    f64::from_bits(TAG_UNDEFINED)
}

/// node's `onError(self, error, cb)`.
extern "C" fn im_destroy_on_error(c: *const ClosureHeader, _this: crate::closure::JsThis) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(js_closure_get_capture_f64(c, 0));
    let err = scope.root_nanbox_f64(js_closure_get_capture_f64(c, 1));
    let cb = scope.root_nanbox_f64(js_closure_get_capture_f64(c, 2));
    let r = || this.get_nanbox_f64();
    if !JSValue::from_bits(cb.get_nanbox_u64()).is_pointer() {
        return f64::from_bits(TAG_UNDEFINED);
    }
    let event = scope.root_nanbox_f64(literal_string_value(b"error"));
    let listened = if pristine(r()).is_some() {
        event_emitter::stream_listener_count_for_event(r(), event.get_nanbox_f64()) > 0
    } else {
        let n = call(r(), b"listenerCount", &[event.get_nanbox_f64()]);
        JSValue::from_bits(n.to_bits()).is_number() && n > 0.0
    };
    let undef = f64::from_bits(TAG_UNDEFINED);
    if listened {
        crate::object::property_ops::common::call_with_this_and_args(
            cb.get_nanbox_f64(),
            undef,
            &[err.get_nanbox_f64()],
        );
    } else {
        crate::object::property_ops::common::call_with_this_and_args(
            cb.get_nanbox_f64(),
            undef,
            &[],
        );
    }
    f64::from_bits(TAG_UNDEFINED)
}

/// `if (!this.aborted) { this.aborted = true; this.emit('aborted'); }`.
fn abort(receiver: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(receiver);
    let event = scope.root_nanbox_f64(literal_string_value(b"aborted"));
    if let Some(obj) = pristine(this.get_nanbox_f64()) {
        // SAFETY: a pristine request.
        unsafe {
            if truthy(slot(obj, s::ABORTED)) {
                return;
            }
            set_slot(obj, s::ABORTED, flag(true));
        }
        event_emitter::emit_stream_event(this.get_nanbox_f64(), event.get_nanbox_f64(), &[]);
        return;
    }
    if truthy(get(this.get_nanbox_f64(), b"aborted")) {
        return;
    }
    typed::<im::HI_ATOM_ABORTED>(this.get_nanbox_f64(), b"aborted", Bool(true));
    call(this.get_nanbox_f64(), b"emit", &[event.get_nanbox_f64()]);
}

/// Apply the listener-removal part of `_dump` when no lookup can call JS.
///
/// # Safety
/// `obj` is a live, pristine IncomingMessage.
unsafe fn prepare_unlistened_dump(obj: *mut ObjectHeader) -> bool {
    let mode = slot(obj, emitter_slot::SHAPE_MODE).to_bits();
    let flags = (*crate::gc::header_from_trusted_user_ptr(obj.cast()))._reserved;
    if flags & crate::gc::OBJ_FLAG_FROZEN != 0
        || slot(obj, s::DUMPED).to_bits() != TAG_FALSE
        || !matches!(mode, TAG_TRUE | TAG_FALSE)
        || !event_emitter::data_removal_only_clears_shape_mode(slot(obj, emitter_slot::EVENTS))
    {
        return false;
    }
    set_slot(obj, s::DUMPED, flag(true));
    set_slot(obj, emitter_slot::SHAPE_MODE, flag(false));
    true
}

/// node's `resOnFinish` check, `_dump()` unless a reader consumes the body,
/// a `resume()` is scheduled, or the request is destroyed.
pub(crate) fn dump_unread(receiver: f64) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(receiver);
    let r = || this.get_nanbox_f64();
    if let Some(obj) = pristine(r()) {
        // SAFETY: a pristine request: own fields in their slots, and
        // `destroyed` is Readable's getter.
        let (consuming, state) =
            unsafe { (slot(obj, s::CONSUMING), slot(obj, readable_slot::STATE)) };
        let [destroyed, resume_scheduled, ended] = read_slots(
            r(),
            [Slot::Destroyed, Slot::ReadableResumeScheduled, Slot::Ended],
        );
        if truthy(consuming) || truthy(destroyed) {
            return;
        }
        if state_view::is_view_of(state, r()) {
            if truthy(resume_scheduled) {
                return;
            }
            // SAFETY: Only private record reads and the view check separate
            // us from the pristine proof. Scheduling itself can run hooks.
            if truthy(ended) && unsafe { prepare_unlistened_dump(obj) } {
                drain_or_resume(r());
            } else {
                dump(r());
            }
            return;
        }
        let state = scope.root_nanbox_f64(state);
        if JSValue::from_bits(state.get_nanbox_u64()).is_pointer()
            && truthy(get(state.get_nanbox_f64(), b"resumeScheduled"))
        {
            return;
        }
        if pristine(r()).is_some() {
            dump(r());
        } else {
            call(r(), b"_dump", &[]);
        }
        return;
    }
    let state = scope.root_nanbox_f64(get(r(), b"_readableState"));
    let resume_scheduled = JSValue::from_bits(state.get_nanbox_u64()).is_pointer()
        && truthy(get(state.get_nanbox_f64(), b"resumeScheduled"));
    if !truthy(get(r(), b"_consuming")) && !resume_scheduled && !truthy(get(r(), b"destroyed")) {
        call(r(), b"_dump", &[]);
    }
}

/// [`dump_unread`] for the http extension's response finish.
///
/// # Safety
/// FFI entry: `this` is a live JS value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_node_http_incoming_message_dump_unread(this: f64) {
    if crate::object::field_get_set::runtime_read_site::object_receiver(this).is_some() {
        dump_unread(this);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::object::node_http_prototypes as http;

    fn empty_request() -> f64 {
        let undef = f64::from_bits(TAG_UNDEFINED);
        let request = unsafe { http::js_node_http_incoming_message_create(undef) };
        unsafe { http::js_node_http_incoming_message_init(request, undef) };
        assert!(pristine(request).is_some());
        js_node_stream_method_push(raw_ptr_from_value(request) as i64, f64::from_bits(TAG_NULL));
        request
    }

    #[test]
    fn dumping_an_empty_request_queues_end_drain_and_resume_without_a_pending_array() {
        let _lock = crate::gc::global_side_table_test_lock();
        let _no_move = crate::gc::GcSuppressScope::new();
        let request = empty_request();
        assert!(!has_truthy_hidden(request, Slot::EndScheduled));
        dump_unread(request);
        assert_eq!(get(request, b"_dumped").to_bits(), TAG_TRUE);
        assert!(readable_is_flowing(request));
        assert!(has_truthy_hidden(request, Slot::EndScheduled));
        assert!(has_truthy_hidden(request, Slot::DrainScheduled));
        assert!(has_truthy_hidden(request, Slot::ReadableResumeScheduled));
        assert!(!has_truthy_hidden(request, Slot::EndEmitted));
        assert!(read_slot(request, Slot::ReadablePending).is_none());
    }

    #[test]
    fn dumping_a_complete_empty_request_calls_read_zero_instead_of_resume() {
        extern "C" fn read_zero(
            _: *const ClosureHeader,
            this: crate::closure::JsThis,
            size: f64,
        ) -> f64 {
            set(this.as_f64(), b"readSize", size);
            set(this.as_f64(), b"readCalled", flag(true));
            f64::from_bits(TAG_UNDEFINED)
        }
        extern "C" fn resume(_: *const ClosureHeader, this: crate::closure::JsThis) -> f64 {
            set(this.as_f64(), b"resumeCalled", flag(true));
            f64::from_bits(TAG_UNDEFINED)
        }

        let _lock = crate::gc::global_side_table_test_lock();
        let _no_move = crate::gc::GcSuppressScope::new();
        let request = empty_request();
        set(request, b"complete", flag(true));
        let read = js_closure_alloc(crate::fn_info!(read_zero, 1), 0);
        let resume = js_closure_alloc(crate::fn_info!(resume, 0), 0);
        set(request, b"read", box_pointer(read.cast()));
        set(request, b"resume", box_pointer(resume.cast()));

        dump(request);

        assert_eq!(get(request, b"readCalled").to_bits(), TAG_TRUE);
        assert_eq!(get(request, b"readSize").to_bits(), 0.0f64.to_bits());
        assert_eq!(get(request, b"resumeCalled").to_bits(), TAG_UNDEFINED);
    }

    #[test]
    fn only_a_finished_request_with_its_own_destroy_takes_the_short_way() {
        extern "C" fn other(_: *const ClosureHeader, _: crate::closure::JsThis) -> f64 {
            f64::from_bits(TAG_UNDEFINED)
        }
        let _lock = crate::gc::global_side_table_test_lock();
        let _no_move = crate::gc::GcSuppressScope::new();
        let own = box_pointer(js_closure_alloc(&IM_DESTROY_INFO, 0).cast());
        let other = box_pointer(js_closure_alloc(crate::fn_info!(other, 0), 0).cast());
        let finished = || {
            let request = empty_request();
            set(request, b"complete", flag(true));
            set_hidden_value(request, Slot::EndEmitted, flag(true));
            request
        };
        assert!(destroy_if_finished(finished(), own));
        assert!(!destroy_if_finished(finished(), other));
        let aborted = finished();
        set(aborted, b"aborted", flag(true));
        assert!(!destroy_if_finished(aborted, own));
        let incomplete = finished();
        set(incomplete, b"complete", flag(false));
        assert!(!destroy_if_finished(incomplete, own));
        let unread = finished();
        set_hidden_value(unread, Slot::EndEmitted, flag(false));
        assert!(!destroy_if_finished(unread, own));
    }

    #[test]
    fn a_request_stays_one_off_its_layout_and_a_plain_object_gets_no_mark() {
        let _lock = crate::gc::global_side_table_test_lock();
        let _no_move = crate::gc::GcSuppressScope::new();
        let request = empty_request();
        let proto = box_pointer(crate::object::js_object_alloc(0, 0).cast());
        crate::object::js_object_set_prototype_of(request, proto);
        assert!(pristine(request).is_none());
        assert!(is_incoming_message(request));

        let other = box_pointer(crate::object::js_object_alloc(0, 0).cast());
        mark_http_incoming(other);
        assert!(!is_incoming_message(other));
        assert!(read_slot(other, Slot::ReadableFlag).is_none());
    }

    fn with_inherited_getter(name: &str, getter: *mut ClosureHeader) -> f64 {
        let proto = crate::object::js_object_alloc(0, 0);
        crate::object::descriptor_state::set_builtin_accessor_descriptor(
            proto as usize,
            name.to_owned(),
            crate::object::AccessorDescriptor {
                get: crate::value::js_nanbox_pointer(getter as i64).to_bits(),
                set: 0,
            },
            crate::object::PropertyAttrs::new(false, false, true),
        );
        crate::object::js_object_create(box_pointer(proto.cast()))
    }

    #[test]
    fn dumping_observes_an_inherited_remove_listener_getter_on_an_empty_event_map() {
        extern "C" fn observe(_: *const ClosureHeader, this: crate::closure::JsThis) -> f64 {
            set(this.as_f64(), b"observed", flag(true));
            f64::from_bits(TAG_UNDEFINED)
        }

        let _lock = crate::gc::global_side_table_test_lock();
        let _no_move = crate::gc::GcSuppressScope::new();
        let request = empty_request();
        let getter = js_closure_alloc(crate::fn_info!(observe, 0), 0);
        let events = with_inherited_getter("removeListener", getter);
        set(events, b"data", f64::from_bits(TAG_UNDEFINED));
        set(request, b"_events", events);
        assert!(pristine(request).is_some());
        dump_unread(request);
        assert_eq!(get(events, b"observed").to_bits(), TAG_TRUE);
        assert!(has_truthy_hidden(request, Slot::ReadableResumeScheduled));
    }

    #[test]
    fn a_dump_that_resumes_reads_the_buffer_on_the_next_tick() {
        extern "C" fn pause(_: *const ClosureHeader, this: crate::closure::JsThis) -> f64 {
            let request = get(this.as_f64(), b"request");
            js_node_stream_method_pause(raw_ptr_from_value(request) as i64);
            box_pointer(crate::array::js_array_alloc(0).cast())
        }

        let _lock = crate::gc::global_side_table_test_lock();
        let _no_move = crate::gc::GcSuppressScope::new();
        let request = empty_request();
        let getter = js_closure_alloc(crate::fn_info!(pause, 0), 0);
        let state = with_inherited_getter("buffer", getter);
        set(state, b"request", request);
        set(request, b"_readableState", state);
        dump_unread(request);
        assert!(!readable_is_paused(request));
        assert!(!has_truthy_hidden(request, Slot::DrainScheduled));
        assert!(!has_truthy_hidden(request, Slot::EndScheduled));
        assert!(has_truthy_hidden(request, Slot::ReadableResumeScheduled));
    }
}

#[rustfmt::skip] crate::realm_decl! { info crate::fn_info!(export static IM_DUMP_INFO = crate::node_stream::http_incoming::im_dump, 3; with_declared(3)); realm { "node:http.IncomingMessage.prototype._dump", capture = property_key, constructible = true, spec = {length = 0}, emit = metadata(realm_node_http_incomingmessage_prototype_dump_metadata); } }
#[rustfmt::skip] crate::realm_decl! { info crate::fn_info!(export static IM_READ_INFO = crate::node_stream::http_incoming::im_read, 3; with_declared(3)); realm { "node:http.IncomingMessage.prototype._read", capture = property_key, constructible = true, spec = {length = 1}, emit = metadata(realm_node_http_incomingmessage_prototype_read_metadata); } }
#[rustfmt::skip] crate::realm_decl! { info crate::fn_info!(export static IM_DESTROY_INFO = crate::node_stream::http_incoming::im_destroy, 3; with_declared(3)); realm { "node:http.IncomingMessage.prototype._destroy", capture = property_key, constructible = true, spec = {length = 2}, emit = metadata(realm_node_http_incomingmessage_prototype_destroy_metadata); } }

/// The method body of `IncomingMessage.prototype[name]` when it is one of
/// this module's, for the prototype's build.
pub(crate) fn method_info(name: &str) -> Option<*const crate::closure::JsFunctionInfo> {
    let info: &crate::closure::JsFunctionInfo = match name {
        "_dump" => &IM_DUMP_INFO,
        "_read" => &IM_READ_INFO,
        "_destroy" => &IM_DESTROY_INFO,
        _ => return None,
    };
    Some(info as *const _)
}
