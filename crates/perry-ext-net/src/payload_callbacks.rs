//! The queue of `write` and `end` callbacks a Socket still owes its program.

use super::payload_socket::{error, is_callback, link, state};
use super::payload_transport::{self as p, SOCKET};
use super::{payload_events as events, payload_provider as provider};
use perry_ffi::native_payload as np;
use perry_ffi::{ArrayHeader, JsThis, JsValue, RawClosureHeader, TransientRootScope};

unsafe extern "C" {
    fn js_array_shift_f64(array: *mut ArrayHeader) -> f64;
    fn js_array_from_jsvalue(elements: *const u64, count: u32) -> *mut ArrayHeader;
    fn js_queue_next_tick(callback: i64);
}

fn array_ptr(array: f64) -> *mut ArrayHeader {
    JsValue::from_bits(array.to_bits()).as_pointer()
}

pub(crate) enum CallbackKind {
    Write,
    End,
}

/// Only the last retired entry stays in the queue. Its undefined callback
/// marks it vacant; registrations only ever publish callable values.
///
/// # Safety
/// The queue is a rooted binding array. Use the result before allocation or JS.
unsafe fn vacant_callback_entry(queue: *mut ArrayHeader) -> Option<*mut ArrayHeader> {
    unsafe {
        if perry_ffi::js_array_length(queue) != 1 {
            return None;
        }
        let entry = perry_ffi::js_array_get(queue, 0).as_pointer::<ArrayHeader>();
        perry_ffi::js_array_get(entry, 1)
            .is_undefined()
            .then_some(entry)
    }
}

/// `value`, or a closure that calls it when it is a function without a heap cell
/// of its own, as a class reference is: the callback queue holds addresses.
pub(crate) fn as_callback(value: f64) -> f64 {
    unsafe extern "C" {
        fn js_value_typeof_tag(value: f64) -> u32;
    }
    const FUNCTION: u32 = 5;
    // SAFETY: The classifier accepts any NaN-boxed JS value.
    if is_callback(value) || unsafe { js_value_typeof_tag(value) } != FUNCTION {
        return value;
    }
    let scope = TransientRootScope::enter();
    let value = scope.root_nanbox(value);
    let info = perry_ffi::js_function_info!(call_captured, 1; with_flags(perry_ffi::FN_BUILTIN));
    let closure = perry_ffi::alloc_closure(info, 1);
    // SAFETY: The closure was allocated with this slot, and nothing allocates in between.
    unsafe { perry_ffi::set_closure_capture_f64(closure, 0, value.get()) };
    f64::from_bits(JsValue::from_object_ptr(closure).bits())
}

unsafe extern "C" fn call_captured(closure: *const RawClosureHeader, _: JsThis, arg: f64) -> f64 {
    // SAFETY: `as_callback` stored a function in the slot.
    unsafe {
        let callback = perry_ffi::closure_capture_f64(closure, 0);
        perry_ffi::call_value(callback, JsThis::UNDEFINED, &[arg])
    }
}

pub(crate) fn register_callback(owner: f64, callback: f64, kind: CallbackKind) -> u64 {
    if !is_callback(callback) {
        return 0;
    }
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let callback = scope.root_nanbox(callback);
    // A TLS wrapper owns the callback queue but its parent owns the sequence.
    // SAFETY: The rooted owner's projection ends before any allocation or JS.
    let window = unsafe {
        np::project::<p::SocketPayload>(owner.get(), &SOCKET)
            .ok()
            .filter(|w| {
                !(*w.payload).ext.tls_parent && JsValue::from_bits(w.state.to_bits()).is_pointer()
            })
    };
    let socket = window
        .as_ref()
        .map_or_else(|| link(owner.get()), |w| w.link);
    let _account = p::AccountSocket(socket);
    // SAFETY: The retained link belongs to this agent; projection checks family/open lifecycle, and
    // field/core access ends before allocation or JS.
    let user = unsafe {
        let payload = match &window {
            Some(w) => w.payload,
            None => p::socket_ptr(socket).unwrap_or_else(super::payload_prototype::throw_miss),
        };
        let fields = &mut (*payload).ext;
        fields.callback_seq = fields.callback_seq.checked_add(1).unwrap_or_else(|| {
            perry_ffi::throw_with_code(
                "Socket callback sequence exhausted",
                "ERR_OUT_OF_RANGE",
                perry_ffi::ErrorKind::RangeError,
            )
        });
        fields.callback_seq
    };
    let state = scope.root_nanbox(window.map_or_else(|| state(owner.get()), |w| w.state));
    let callbacks = scope.root_nanbox(p::record_get(state.get(), "callbacks"));
    // SAFETY: the new entry and the queue are rooted; each call reloads their addresses, and the
    // callback's word is written into the entry before anything can move it.
    unsafe {
        let token = JsValue::from_number(user as f64);
        let end = JsValue::from_bool(matches!(kind, CallbackKind::End));
        if let Some(entry) = vacant_callback_entry(array_ptr(callbacks.get())) {
            // In-bounds stores on our dense entry run the array barrier without growing it.
            perry_ffi::js_array_set(entry, 0, token);
            if perry_ffi::js_array_get(entry, 2).bits() != end.bits() {
                perry_ffi::js_array_set(entry, 2, end);
            }
            perry_ffi::js_array_set(entry, 1, JsValue::from_bits(callback.get().to_bits()));
            return user;
        }
        let entry = [token, JsValue::UNDEFINED, end].map(|v| v.bits());
        let entry = scope.root_addr(js_array_from_jsvalue(entry.as_ptr(), 3) as i64);
        perry_ffi::js_array_set(
            entry.get() as *mut ArrayHeader,
            1,
            JsValue::from_bits(callback.get().to_bits()),
        );
        let updated = perry_ffi::js_array_push(
            array_ptr(callbacks.get()),
            JsValue::from_object_ptr(entry.get() as *mut ArrayHeader),
        );
        p::record_set(state.get(), "callbacks", p::boxed_addr(updated as i64));
    }
    user
}

pub(crate) fn write_callback(owner: f64, callback: f64) -> u64 {
    register_callback(owner, callback, CallbackKind::Write)
}

/// Whether an earlier write or end still owes the program its callback.
pub(crate) fn owes_callback(owner: f64) -> bool {
    let callbacks = array_ptr(p::record_get(state(owner), "callbacks"));
    // SAFETY: the binding-created queue is read without an allocation or JS.
    !callbacks.is_null()
        && unsafe {
            perry_ffi::js_array_length(callbacks) != 0 && vacant_callback_entry(callbacks).is_none()
        }
}

/// Writes retire in submission order. Consuming the JS queue's prefix also
/// bounds its retained capacity for long-lived sockets; there is no token map.
pub(crate) fn take_callback(owner: f64, user: u64) -> f64 {
    if user == 0 {
        return p::undefined();
    }
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let state = scope.root_nanbox(state(owner.get()));
    take_callback_from_state(&scope, state.get(), user)
}

pub(crate) fn take_callback_from_state(scope: &TransientRootScope, state: f64, user: u64) -> f64 {
    let callbacks = scope.root_nanbox(p::record_get(state, "callbacks"));
    // SAFETY: This binding-created array is reached through a rooted record; reads/shift are
    // callback-free, with in-bounds queue entries and no retained element pointer.
    unsafe {
        let callbacks_ptr = array_ptr(callbacks.get());
        if callbacks_ptr.is_null() {
            return p::undefined();
        }
        let count = perry_ffi::js_array_length(callbacks_ptr);
        if count == 0 {
            return p::undefined();
        }
        let entry = perry_ffi::js_array_get(callbacks_ptr, 0);
        let entry_ptr = entry.as_pointer::<ArrayHeader>();
        if perry_ffi::js_array_get(entry_ptr, 0).to_number() as u64 != user {
            return p::undefined();
        }
        let callback = perry_ffi::js_array_get(entry_ptr, 1);
        if count == 1 {
            perry_ffi::js_array_set(entry_ptr, 1, JsValue::UNDEFINED);
        } else {
            js_array_shift_f64(callbacks_ptr);
        }
        f64::from_bits(callback.bits())
    }
}

unsafe extern "C" fn cancel_tick(closure: *const RawClosureHeader, _: JsThis) -> f64 {
    unsafe {
        let scope = TransientRootScope::enter();
        let owner = scope.root_nanbox(perry_ffi::closure_capture_f64(closure, 0));
        let callbacks = scope.root_nanbox(perry_ffi::closure_capture_f64(closure, 1));
        let failure = scope.root_nanbox(perry_ffi::closure_capture_f64(closure, 2));
        let resource = scope.root_nanbox(perry_ffi::closure_capture_f64(closure, 3));
        let submitted = scope.root_nanbox(perry_ffi::closure_capture_f64(closure, 4));
        let submitted_until = perry_ffi::closure_capture_f64(closure, 5);
        // An undefined failure is the stream's own destroyed error, named for the
        // call each callback belongs to.
        let failure_for = |end: bool| {
            if !JsValue::from_bits(failure.get().to_bits()).is_undefined() {
                return failure.get();
            }
            let call = if end { "end" } else { "write" };
            error(
                "ERR_STREAM_DESTROYED",
                &format!("Cannot call {call} after a stream was destroyed"),
            )
        };
        // End callbacks use their actual dispatch array as `this`, as Node does.
        // Move them out of the detached queue entries, leaving only their indices;
        // the array below is the invocation source, not a receiver-only copy.
        let mut end_callbacks = scope.root_addr(perry_ffi::js_array_alloc(0) as i64);
        let count = perry_ffi::js_array_length(array_ptr(callbacks.get()));
        for index in 0..count {
            let entry = scope.root_nanbox(f64::from_bits(
                perry_ffi::js_array_get(array_ptr(callbacks.get()), index).bits(),
            ));
            if perry_ffi::js_array_get(array_ptr(entry.get()), 2).bits() == JsValue::TRUE.bits() {
                let callback = scope.root_nanbox(f64::from_bits(
                    perry_ffi::js_array_get(array_ptr(entry.get()), 1).bits(),
                ));
                let position = perry_ffi::js_array_length(end_callbacks.get() as *mut ArrayHeader);
                end_callbacks = scope.root_addr(perry_ffi::js_array_push(
                    end_callbacks.get() as *mut ArrayHeader,
                    JsValue::from_bits(callback.get().to_bits()),
                ) as i64);
                perry_ffi::js_array_set(
                    array_ptr(entry.get()),
                    1,
                    JsValue::from_number(position as f64),
                );
            }
        }
        loop {
            if perry_ffi::js_array_length(array_ptr(callbacks.get())) == 0 {
                break;
            }
            let entry = scope.root_nanbox(js_array_shift_f64(array_ptr(callbacks.get())));
            if perry_ffi::js_array_get(array_ptr(entry.get()), 2).bits() == JsValue::TRUE.bits() {
                // One that joined while this job ran still holds the callback itself.
                let slot = perry_ffi::js_array_get(array_ptr(entry.get()), 1);
                let callback = scope.root_nanbox(f64::from_bits(if slot.is_number() {
                    perry_ffi::js_array_get(
                        end_callbacks.get() as *mut ArrayHeader,
                        slot.to_number() as u32,
                    )
                    .bits()
                } else {
                    slot.bits()
                }));
                // The real queued TickObject already owns context/exception restoration.
                // Reload the rooted dispatch array after each potentially reentrant call.
                events::call(
                    callback.get(),
                    JsThis::from_f64(p::boxed_addr(end_callbacks.get())),
                    &[failure_for(true)],
                );
            } else {
                let token = perry_ffi::js_array_get(array_ptr(entry.get()), 0).to_number();
                let callback = scope.root_nanbox(f64::from_bits(
                    perry_ffi::js_array_get(array_ptr(entry.get()), 1).bits(),
                ));
                let result = if token < submitted_until {
                    submitted.get()
                } else {
                    failure_for(false)
                };
                events::call_in(resource.get(), callback.get(), JsThis::UNDEFINED, &[result]);
            }
        }
        let _ = owner;
        p::undefined()
    }
}

/// Which of the owed write callbacks belong to data that left the Socket.
pub(crate) enum Submitted {
    None,
    /// Every one before this callback.
    Before(u64),
    /// Only the oldest: Node has one write in flight and buffers the others.
    Oldest,
}

/// End every owed callback on the next tick with `error`; undefined is the
/// stream's own ERR_STREAM_DESTROYED.
pub(crate) fn cancel_callbacks(owner: f64, state: f64, error: f64) {
    if let Some(job) = cancel_job(owner, state, Submitted::None, p::undefined(), error) {
        // SAFETY: the fresh closure goes to the tick queue before anything allocates.
        unsafe { js_queue_next_tick(job) };
    }
}

/// Take the owed callbacks into a job that calls them: the `submitted` writes
/// with `result`, the others with `error` as [`cancel_callbacks`] does.
pub(crate) fn cancel_job(
    owner: f64,
    state: f64,
    submitted: Submitted,
    result: f64,
    error: f64,
) -> Option<i64> {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let state = scope.root_nanbox(state);
    let error = scope.root_nanbox(error);
    let result = scope.root_nanbox(result);
    let callbacks = scope.root_nanbox(p::record_get(state.get(), "callbacks"));
    // SAFETY: The queue and its entries are rooted, private dense arrays.
    if unsafe {
        let queue = array_ptr(callbacks.get());
        perry_ffi::js_array_length(queue) == 0 || vacant_callback_entry(queue).is_some()
    } {
        return None;
    }
    let submitted_until = match submitted {
        Submitted::None => 0.0,
        Submitted::Before(token) => token as f64,
        // SAFETY: the rooted queue is not empty and its entries are arrays.
        Submitted::Oldest => unsafe {
            let entry = perry_ffi::js_array_get(array_ptr(callbacks.get()), 0);
            perry_ffi::js_array_get(entry.as_pointer(), 0).to_number() + 1.0
        },
    };
    // SAFETY: This allocation runs on the owning agent; its array result is rooted or installed
    // into a rooted record before further allocation.
    let replacement = unsafe { perry_ffi::js_array_alloc(0) };
    p::record_set(state.get(), "callbacks", p::boxed_addr(replacement as i64));
    let resource = scope.root_nanbox(provider::write_resource(owner.get()));
    let job = scope.root_addr(perry_ffi::alloc_closure(
        perry_ffi::js_function_info!(cancel_tick, 0; with_flags(perry_ffi::FN_BUILTIN)),
        6,
    ) as i64);
    // SAFETY: The rooted closure was allocated with these capture slots; every JS capture is rooted
    // until the scheduled job owns its traced edge.
    unsafe {
        let job_ptr = job.get() as *mut RawClosureHeader;
        perry_ffi::set_closure_capture_f64(job_ptr, 0, owner.get());
        perry_ffi::set_closure_capture_f64(job_ptr, 1, callbacks.get());
        perry_ffi::set_closure_capture_f64(job_ptr, 2, error.get());
        perry_ffi::set_closure_capture_f64(job_ptr, 3, resource.get());
        perry_ffi::set_closure_capture_f64(job_ptr, 4, result.get());
        perry_ffi::set_closure_capture_f64(job_ptr, 5, submitted_until);
    }
    p::record_set(state.get(), CANCELLED, callbacks.get());
    Some(job.get())
}

/// The queue of the last cancelled job, which is empty once the job has run.
const CANCELLED: &str = "cancelledCallbacks";

/// Hands the callback of an `end()` on a destroyed Socket to the job that calls
/// the owed write callbacks. False when none is owed any more.
pub(crate) fn join_cancelled(state: f64, callback: f64) -> bool {
    let scope = TransientRootScope::enter();
    let callbacks = scope.root_nanbox(p::record_get(state, CANCELLED));
    let callback = scope.root_nanbox(callback);
    if !JsValue::from_bits(callbacks.get().to_bits()).is_pointer() {
        return false;
    }
    // SAFETY: the queue is a rooted private array, and growth leaves a forward
    // behind for the job, which holds the same array.
    unsafe {
        if perry_ffi::js_array_length(array_ptr(callbacks.get())) == 0 {
            return false;
        }
        let entry = scope.root_addr(perry_ffi::js_array_alloc(3) as i64);
        for value in [
            JsValue::from_number(0.0),
            JsValue::from_bits(callback.get().to_bits()),
            JsValue::TRUE,
        ] {
            perry_ffi::js_array_push(entry.get() as *mut ArrayHeader, value);
        }
        perry_ffi::js_array_push(
            array_ptr(callbacks.get()),
            JsValue::from_bits(p::boxed_addr(entry.get()).to_bits()),
        );
    }
    true
}
