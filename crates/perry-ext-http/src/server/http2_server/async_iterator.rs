//! `[Symbol.asyncIterator]()` and `iterator()` of a server `Http2Stream`, of the
//! compat request and of a client's `http.IncomingMessage`: node's `createAsyncIterator`
//! (`lib/internal/streams/readable.js`) over the reader of `request`, with the
//! part of its `eos()` that watches the readable side.
//!
//! The state is the captures of one closure, [`pump`], which the listeners and
//! the iterator's methods capture: the collector then traces and frees all of
//! it together.

use perry_ffi::{
    JsThis, JsValue, Promise, RawClosureHeader, TransientRootScope, TransientRootedAddr,
    TransientRootedNanbox, js_array_alloc, js_array_get, js_array_push, js_array_set,
    js_function_info, js_object_alloc_with_shape, js_object_set_field,
};

use super::controls::is_nullish;
use super::server_stream;
use super::*;
use crate::client_incoming_read;
use crate::server::request;
use crate::server::types::{PTR_MASK, TAG_FALSE, TAG_NULL};

unsafe extern "C" {
    fn js_abort_error_value() -> f64;
    fn js_promise_new() -> *mut Promise;
    fn js_promise_resolve(promise: *mut Promise, value: f64);
    fn js_promise_reject(promise: *mut Promise, reason: f64);
    fn js_queue_microtask(callback: i64);
    fn js_queue_next_tick_args(callback: i64, args: *const f64, count: i32);
    fn js_symbol_well_known_async_iterator() -> f64;
    fn js_object_set_symbol_property(object: f64, symbol: f64, value: f64) -> f64;
}

/// The stream or request, boxed.
const OWNER: u32 = 0;
/// `undefined` while the stream is active, `null` once it ended, or its error.
const ERROR: u32 = 1;
const FLAGS: u32 = 2;
/// The promise of the `next()` under way.
const PENDING: u32 = 3;
/// What was asked meanwhile: a list of arrays (request, value, promise, next).
const FIRST: u32 = 4;
const LAST: u32 = 5;
/// The first of the listeners, in the order of [`LISTENERS`].
const FIRST_LISTENER: u32 = 6;
const SLOTS: u32 = FIRST_LISTENER + LISTENERS.len() as u32;

const STARTED: u32 = 1;
const COMPLETED: u32 = 2;
const DESTROY_ON_RETURN: u32 = 4;
/// `next()` found nothing: the next event of the stream reads again.
const WAITING: u32 = 8;
/// The end of the stream was reported, or no longer matters.
const SETTLED: u32 = 16;

const LISTENERS: [(&str, Event); 5] = [
    ("readable", Event::Readable),
    ("aborted", Event::Close),
    ("end", Event::End),
    ("error", Event::Error),
    ("close", Event::Close),
];

#[derive(Clone, Copy, PartialEq)]
enum Event {
    Readable,
    End,
    Error,
    Close,
}

#[derive(Clone, Copy, PartialEq)]
enum Request {
    Next,
    Return,
    Throw,
}

const REQUESTS: [Request; 3] = [Request::Next, Request::Return, Request::Throw];

/// Whether `owner` is the response of a client's request, which has a reader of
/// its own.
fn is_response(owner: i64) -> bool {
    crate::client_surface::js_http_is_incoming_message(owner) != 0
}

unsafe fn call(owner: i64, method: &str, args: &[f64]) {
    if is_response(owner) {
        unsafe { crate::client_dispatch_ext::incoming_message_method(owner, method, args) };
    } else {
        unsafe { server_stream::call(owner, method, args) };
    }
}

fn is_over(owner: i64) -> bool {
    match is_response(owner) {
        true => client_incoming_read::is_over(owner),
        false => server_stream::is_over(owner),
    }
}

fn outcome(owner: i64) -> f64 {
    match is_response(owner) {
        true => client_incoming_read::outcome(owner),
        false => server_stream::outcome(owner),
    }
}

fn is_destroyed(owner: i64) -> bool {
    match is_response(owner) {
        true => client_incoming_read::is_destroyed(owner),
        false => server_stream::is_destroyed(owner),
    }
}

/// A loop that leaves a response early aborts its request, as in Node.
fn abandon(owner: i64) {
    if is_response(owner) {
        client_incoming_read::abort_request(owner);
    } else {
        let error = unsafe { js_abort_error_value() };
        server_stream::destroy_aborted(owner, error);
    }
}

fn read(owner: i64) -> f64 {
    match is_response(owner) {
        true => client_incoming_read::read(owner, f64::NAN),
        false => request::read_chunk(server_stream::reader(owner)),
    }
}

fn undefined() -> f64 {
    f64::from_bits(TAG_UNDEFINED)
}

fn boxed<T>(ptr: *mut T) -> f64 {
    f64::from_bits(JsValue::from_object_ptr(ptr).bits())
}

fn address(value: f64) -> i64 {
    (value.to_bits() & PTR_MASK) as i64
}

/// The iterator of `owner`, a server stream, a request or a response.
pub(crate) fn create(owner: i64, destroy_on_return: bool) -> f64 {
    let scope = TransientRootScope::enter();
    let state = perry_ffi::alloc_closure(
        js_function_info!(pump, 0; with_flags(perry_ffi::FN_BUILTIN)),
        SLOTS,
    );
    let iterator = Iterator {
        state: scope.root_addr(state as i64),
        scope: &scope,
    };
    for slot in 0..SLOTS {
        iterator.set(slot, undefined());
    }
    iterator.set(OWNER, object::value(owner));
    let flags = if destroy_on_return {
        DESTROY_ON_RETURN
    } else {
        0
    };
    iterator.set(FLAGS, f64::from(flags));

    let next = iterator.method(js_function_info!(next, 0));
    let return_ = iterator.method(js_function_info!(return_, 1));
    let throw = iterator.method(js_function_info!(throw, 1));
    let this = iterator.method(js_function_info!(itself, 0));
    let keys = ["next", "return", "throw", "stream"];
    let object = scope.root_nanbox(object_of(&keys));
    let owner = scope.root_nanbox(iterator.get(OWNER));
    for (index, value) in [next, return_, throw, owner].into_iter().enumerate() {
        unsafe {
            js_object_set_field(
                address(object.get()) as *mut perry_ffi::ObjectHeader,
                index as u32,
                JsValue::from_bits(value.get().to_bits()),
            )
        };
    }
    unsafe {
        js_object_set_symbol_property(
            object.get(),
            js_symbol_well_known_async_iterator(),
            this.get(),
        )
    };
    object.get()
}

fn object_of(keys: &[&str]) -> f64 {
    let (packed, shape) = perry_ffi::build_object_shape(keys);
    boxed(unsafe {
        js_object_alloc_with_shape(
            shape,
            keys.len() as u32,
            packed.as_ptr(),
            packed.len() as u32,
        )
    })
}

/// `options.destroyOnReturn` of `iterator(options)`.
pub(crate) fn destroy_on_return(options: Option<f64>) -> bool {
    let Some(options) = options.filter(|options| options.to_bits() != TAG_UNDEFINED) else {
        return true;
    };
    if !server_stream::is_plain_object(options) {
        server_stream::throw_invalid_type("options", "of type object", options);
    }
    let options = JsValue::from_bits(options.to_bits());
    perry_ffi::object_field_by_name(options, "destroyOnReturn").bits() != TAG_FALSE
}

struct Iterator<'a> {
    state: TransientRootedAddr,
    scope: &'a TransientRootScope,
}

impl<'a> Iterator<'a> {
    /// The iterator whose state `closure` captures.
    fn captured(scope: &'a TransientRootScope, closure: *const RawClosureHeader) -> Self {
        let state = address(unsafe { perry_ffi::closure_capture_f64(closure, 0) });
        Self {
            state: scope.root_addr(state),
            scope,
        }
    }

    fn get(&self, slot: u32) -> f64 {
        unsafe { perry_ffi::closure_capture_f64(self.state.get() as *const RawClosureHeader, slot) }
    }

    fn set(&self, slot: u32, value: f64) {
        unsafe {
            perry_ffi::set_closure_capture_f64(
                self.state.get() as *mut RawClosureHeader,
                slot,
                value,
            )
        };
    }

    fn is(&self, flag: u32) -> bool {
        self.get(FLAGS) as u32 & flag != 0
    }

    fn flag(&self, flag: u32, on: bool) {
        let flags = self.get(FLAGS) as u32;
        let flags = if on { flags | flag } else { flags & !flag };
        self.set(FLAGS, f64::from(flags));
    }

    fn owner(&self) -> i64 {
        let owner = self.get(OWNER);
        match object::handle_of(owner) {
            // The response of a client's request can be an object of its own.
            0 => address(owner),
            handle => handle,
        }
    }

    fn pending(&self) -> bool {
        !is_nullish(self.get(PENDING))
    }

    fn method(&self, info: &'static perry_ffi::JsFunctionInfo) -> TransientRootedNanbox {
        self.closure(info, Event::Readable)
    }

    fn closure(
        &self,
        info: &'static perry_ffi::JsFunctionInfo,
        event: Event,
    ) -> TransientRootedNanbox {
        let closure = perry_ffi::alloc_closure(info, 2);
        unsafe {
            perry_ffi::set_closure_capture_f64(
                closure,
                0,
                boxed(self.state.get() as *mut RawClosureHeader),
            );
            perry_ffi::set_closure_capture_f64(closure, 1, f64::from(event as u32));
        }
        self.scope.root_nanbox(boxed(closure))
    }

    /// Run `on` or `off` of the owner.
    fn listen(&self, method: &str, event: &str, listener: f64) {
        let listener = self.scope.root_nanbox(listener);
        let event = string_value(event);
        unsafe { call(self.owner(), method, &[event, listener.get()]) };
    }

    fn start(&self) {
        self.flag(STARTED, true);
        let info = js_function_info!(on_event, 1; with_flags(perry_ffi::FN_BUILTIN));
        let over = is_over(self.owner());
        for (index, (event, kind)) in LISTENERS.into_iter().enumerate() {
            // Of a stream that is over, eos() hears nothing but still takes
            // its error.
            if over && !matches!(kind, Event::Readable | Event::Error) {
                continue;
            }
            // An aborted response still emits its 'error'.
            if event == "aborted" && is_response(self.owner()) {
                continue;
            }
            let listener = self.closure(info, kind);
            self.set(FIRST_LISTENER + index as u32, listener.get());
            self.listen("on", event, listener.get());
        }
        if over {
            // As the stream is now: a loop that starts after `close()` does not
            // see it end.
            let outcome = self.scope.root_nanbox(outcome(self.owner()));
            let report = self.closure(info, Event::Error);
            unsafe { js_queue_next_tick_args(address(report.get()), &outcome.get(), 1) };
        }
    }

    /// What happened to the stream lets a waiting `next()` look again.
    fn wake(&self) {
        if self.is(WAITING) {
            self.flag(WAITING, false);
            unsafe { js_queue_microtask(self.state.get()) };
        }
    }

    /// Complete the iterator, and destroy a stream that is still active or
    /// detach from it.
    fn finalize(&self) {
        self.flag(COMPLETED, true);
        let active = self.get(ERROR).to_bits() == TAG_UNDEFINED;
        if active && self.is(DESTROY_ON_RETURN) {
            if !is_destroyed(self.owner()) {
                abandon(self.owner());
            }
            return;
        }
        self.flag(SETTLED, true);
        for (index, (event, _)) in LISTENERS.into_iter().enumerate() {
            let listener = self.get(FIRST_LISTENER + index as u32);
            if !is_nullish(listener) {
                self.listen("off", event, listener);
            }
        }
    }

    fn resolve(&self, promise: &TransientRootedNanbox, value: f64, done: bool) {
        let value = self.scope.root_nanbox(value);
        let result = self.scope.root_nanbox(object_of(&["value", "done"]));
        let object = address(result.get()) as *mut perry_ffi::ObjectHeader;
        unsafe {
            js_object_set_field(object, 0, JsValue::from_bits(value.get().to_bits()));
            js_object_set_field(object, 1, JsValue::from_bits(bool_value(done).to_bits()));
            js_promise_resolve(address(promise.get()) as *mut Promise, result.get());
        }
    }

    fn reject(&self, promise: &TransientRootedNanbox, error: f64) {
        unsafe { js_promise_reject(address(promise.get()) as *mut Promise, error) };
    }

    /// Settle `promise` with the next chunk or the end, or leave it pending.
    fn advance(&self, promise: &TransientRootedNanbox) {
        self.set(PENDING, promise.get());
        let owner = self.owner();
        let chunk = match is_destroyed(owner) {
            true => f64::from_bits(TAG_NULL),
            false => read(owner),
        };
        let chunk = self.scope.root_nanbox(chunk);
        let error = self.scope.root_nanbox(self.get(ERROR));
        let waits = chunk.get().to_bits() == TAG_NULL && error.get().to_bits() == TAG_UNDEFINED;
        self.flag(WAITING, waits);
        if waits {
            return;
        }
        self.set(PENDING, undefined());
        if chunk.get().to_bits() != TAG_NULL {
            return self.resolve(promise, chunk.get(), false);
        }
        self.finalize();
        if error.get().to_bits() == TAG_NULL {
            self.resolve(promise, undefined(), true);
        } else {
            self.reject(promise, error.get());
        }
    }

    fn process(&self, request: Request, value: f64, promise: &TransientRootedNanbox) {
        let value = self.scope.root_nanbox(value);
        match request {
            Request::Next if self.is(COMPLETED) => self.resolve(promise, undefined(), true),
            Request::Next => {
                if !self.is(STARTED) {
                    self.start();
                }
                self.advance(promise);
            }
            Request::Return => {
                if !self.is(COMPLETED) && self.is(STARTED) {
                    self.finalize();
                }
                self.flag(COMPLETED, true);
                self.resolve(promise, value.get(), true);
            }
            Request::Throw => {
                if !self.is(COMPLETED) && self.is(STARTED) {
                    self.set(ERROR, value.get());
                    self.finalize();
                }
                self.flag(COMPLETED, true);
                self.reject(promise, value.get());
            }
        }
    }

    /// Answer `next()`, `return()` or `throw()`, after those before it.
    fn request(&self, request: Request, value: f64) -> f64 {
        let value = self.scope.root_nanbox(value);
        let promise = self.scope.root_nanbox(boxed(unsafe { js_promise_new() }));
        if self.pending() {
            self.queue(request, value.get(), &promise);
        } else {
            self.process(request, value.get(), &promise);
            self.drain();
        }
        promise.get()
    }

    fn queue(&self, request: Request, value: f64, promise: &TransientRootedNanbox) {
        let value = self.scope.root_nanbox(value);
        let item = self.scope.root_nanbox(boxed(unsafe { js_array_alloc(4) }));
        for field in 0..4 {
            let field = match field {
                0 => f64::from(request as u32),
                1 => value.get(),
                2 => promise.get(),
                _ => undefined(),
            };
            let array = address(item.get()) as *mut perry_ffi::ArrayHeader;
            unsafe { js_array_push(array, JsValue::from_bits(field.to_bits())) };
        }
        let last = self.get(LAST);
        if is_nullish(last) {
            self.set(FIRST, item.get());
        } else {
            let last = address(last) as *mut perry_ffi::ArrayHeader;
            unsafe { js_array_set(last, 3, JsValue::from_bits(item.get().to_bits())) };
        }
        self.set(LAST, item.get());
    }

    /// Answer the requests that waited for the last one.
    fn drain(&self) {
        while !self.pending() && !is_nullish(self.get(FIRST)) {
            let scope = TransientRootScope::enter();
            let this = Iterator {
                state: scope.root_addr(self.state.get()),
                scope: &scope,
            };
            let item = address(this.get(FIRST)) as *const perry_ffi::ArrayHeader;
            let field = |index| f64::from_bits(unsafe { js_array_get(item, index) }.bits());
            let (request, value, next) = (field(0) as usize, field(1), field(3));
            let promise = scope.root_nanbox(field(2));
            this.set(FIRST, next);
            if is_nullish(next) {
                this.set(LAST, next);
            }
            this.process(REQUESTS[request], value, &promise);
        }
    }
}

/// Read again for the `next()` under way. Its closure holds the state.
unsafe extern "C" fn pump(closure: *const RawClosureHeader, _: JsThis) -> f64 {
    let scope = TransientRootScope::enter();
    let iterator = Iterator {
        state: scope.root_addr(closure as i64),
        scope: &scope,
    };
    if iterator.pending() {
        let promise = scope.root_nanbox(iterator.get(PENDING));
        iterator.advance(&promise);
        iterator.drain();
    }
    undefined()
}

unsafe extern "C" fn on_event(closure: *const RawClosureHeader, _: JsThis, error: f64) -> f64 {
    let scope = TransientRootScope::enter();
    let error = scope.root_nanbox(error);
    let event = unsafe { perry_ffi::closure_capture_f64(closure, 1) } as u32;
    let iterator = Iterator::captured(&scope, closure);
    if event != Event::Readable as u32 {
        if iterator.is(SETTLED) {
            return undefined();
        }
        iterator.flag(SETTLED, true);
        let outcome = if event == Event::Error as u32 {
            error.get()
        } else if event == Event::End as u32 {
            f64::from_bits(TAG_NULL)
        } else {
            outcome(iterator.owner())
        };
        iterator.set(ERROR, outcome);
    }
    iterator.wake();
    undefined()
}

unsafe extern "C" fn next(closure: *const RawClosureHeader, _: JsThis) -> f64 {
    let scope = TransientRootScope::enter();
    Iterator::captured(&scope, closure).request(Request::Next, undefined())
}

unsafe extern "C" fn return_(closure: *const RawClosureHeader, _: JsThis, value: f64) -> f64 {
    let scope = TransientRootScope::enter();
    let value = scope.root_nanbox(value);
    Iterator::captured(&scope, closure).request(Request::Return, value.get())
}

unsafe extern "C" fn throw(closure: *const RawClosureHeader, _: JsThis, error: f64) -> f64 {
    let scope = TransientRootScope::enter();
    let error = scope.root_nanbox(error);
    Iterator::captured(&scope, closure).request(Request::Throw, error.get())
}

unsafe extern "C" fn itself(_: *const RawClosureHeader, this: JsThis) -> f64 {
    this.as_f64()
}
