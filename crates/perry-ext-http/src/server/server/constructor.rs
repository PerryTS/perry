//! node:http Server(options, requestListener), lib/_http_server.js.
//! Finish each [[Get]] and its validation before observing the next option.

use super::{HttpServer, MAX_REQUEST_TIMEOUT_MS};
use perry_ffi::{alloc_string, JsValue, TransientRootScope, TransientRootedNanbox};

unsafe extern "C" {
    pub(super) fn js_reflect_get(target: f64, key: f64, receiver: f64) -> f64;
    fn js_is_truthy(value: f64) -> i32;
    fn js_value_typeof_tag(value: f64) -> u32;
    fn js_array_is_array(value: f64) -> f64;
    fn js_put_value_set(target: f64, key: f64, value: f64, receiver: f64, strict: i32) -> f64;
    fn js_event_emitter_subclass_init(owner: f64, options: f64) -> f64;
    pub(super) fn js_http_server_incoming_key() -> f64;
    pub(super) fn js_http_server_response_key() -> f64;
    fn js_http_server_optimize_key() -> f64;
    fn js_http_server_async_id_key() -> f64;
    pub(super) fn js_http_server_unique_key() -> f64;
    fn js_http_option_incoming_message(options: f64) -> f64;
    fn js_http_option_server_response(options: f64) -> f64;
    fn js_http_option_should_upgrade(options: f64) -> f64;
    fn js_http_default_should_upgrade() -> f64;
    fn js_http_default_incoming_message() -> f64;
    fn js_http_default_server_response() -> f64;
    fn js_node_stream_get_default_hwm(object_mode: f64) -> f64;
    fn js_number_from_value(value: f64) -> f64;
    fn js_rel_gt(left: f64, right: f64) -> f64;
    fn js_rel_lt(left: f64, right: f64) -> f64;
    fn js_runtime_validate_integer_arg(value: f64, name: *const u8, len: u32, min: f64, max: f64);
    fn js_http_invalid_arg_type(
        value: f64,
        name: *const u8,
        len: usize,
        expected: *const u8,
        expected_len: usize,
    ) -> !;
    fn js_http_check_validation_mode(value: f64, parser_was_set: bool);
    fn js_http_headers_timeout_range(value: f64) -> !;
}

fn boxed(value: f64) -> JsValue {
    JsValue::from_bits(value.to_bits())
}

fn truthy(value: f64) -> bool {
    // SAFETY: the input is a live JS value on this agent.
    unsafe { js_is_truthy(value) != 0 }
}

fn callable(value: f64) -> bool {
    // ValueTypeofTag::Function, including callable proxies.
    unsafe { js_value_typeof_tag(value) == 5 }
}

fn invalid_type(value: f64, name: &'static str, expected: &'static str) -> ! {
    // SAFETY: both UTF-8 literals remain live for the complete call.
    unsafe {
        js_http_invalid_arg_type(
            value,
            name.as_ptr(),
            name.len(),
            expected.as_ptr(),
            expected.len(),
        )
    }
}

fn word(value: JsValue) -> f64 {
    f64::from_bits(value.bits())
}

pub(super) fn key(name: &str) -> f64 {
    word(JsValue::from_string_ptr(alloc_string(name).as_raw()))
}

#[derive(Clone, Copy)]
pub(super) struct Receiver(TransientRootedNanbox);

impl Receiver {
    pub(super) fn value(self) -> f64 {
        self.0.get()
    }

    fn set_key(self, key: f64, value: f64) {
        unsafe { js_put_value_set(self.value(), key, value, self.value(), 1) };
    }

    pub(super) fn set(self, name: &str, value: f64) {
        let scope = TransientRootScope::enter();
        let value = scope.root_nanbox(value);
        self.set_key(key(name), value.get());
    }

    pub(super) fn symbol(self, symbol: unsafe extern "C" fn() -> f64, value: f64) {
        let scope = TransientRootScope::enter();
        let value = scope.root_nanbox(value);
        self.set_key(unsafe { symbol() }, value.get());
    }

    fn get(self, name: &'static [u8]) -> f64 {
        unsafe { perry_ffi::runtime_get(self.value(), name) }
    }

    pub(super) fn on(self, event: &'static str, listener: f64) {
        let scope = TransientRootScope::enter();
        let listener = scope.root_nanbox(listener);
        let event = scope.root_nanbox(key(event));
        unsafe { perry_ffi::runtime_call(self.value(), b"on", &[event.get(), listener.get()]) };
    }
}

pub(super) struct Options(TransientRootedNanbox);

impl Options {
    /// The options object itself, or `undefined` when none was passed.
    pub(super) fn value(&self) -> f64 {
        self.0.get()
    }

    pub(super) fn get(&self, name: &str) -> f64 {
        // A missing options bag stands for Node's frozen, null-prototype kEmptyObject.
        if boxed(self.0.get()).is_undefined() {
            return self.0.get();
        }
        let key = JsValue::from_string_ptr(alloc_string(name).as_raw());
        let target = self.0.get();
        // SAFETY: target has passed validateObject. Reflect.get preserves the
        // receiver for inherited getters and dispatches proxy traps.
        unsafe { js_reflect_get(target, f64::from_bits(key.bits()), target) }
    }

    /// Called after the request, connection and listening registrations.
    /// The length is read once. Indexed getters, coercion of a proxy's
    /// length and each element's toLowerCase can run JavaScript.
    pub(super) fn unique_headers(&self) -> f64 {
        let scope = TransientRootScope::enter();
        let headers = scope.root_nanbox(self.get("uniqueHeaders"));
        if !boxed(unsafe { js_array_is_array(headers.get()) }).to_bool() {
            return f64::from_bits(JsValue::NULL.bits());
        }
        let unique = scope.root_nanbox(f64::from_bits(perry_ffi::alloc_set(0).bits()));
        let length = scope.root_nanbox(unsafe { perry_ffi::runtime_get(headers.get(), b"length") });
        let mut index = 0.0;
        while truthy(unsafe { js_rel_lt(index, length.get()) }) {
            let item_scope = TransientRootScope::enter();
            let item = item_scope
                .root_nanbox(unsafe { js_reflect_get(headers.get(), index, headers.get()) });
            let folded = item_scope
                .root_nanbox(unsafe { perry_ffi::runtime_call(item.get(), b"toLowerCase", &[]) });
            perry_ffi::set_add(boxed(unique.get()), boxed(folded.get()));
            index += 1.0;
        }
        unique.get()
    }

    fn integer(&self, key: &'static str) -> Option<f64> {
        let value = self.get(key);
        if boxed(value).is_undefined() {
            return None;
        }
        // SAFETY: key lives across the call and the runtime consumes a tagged value.
        unsafe {
            js_runtime_validate_integer_arg(
                value,
                key.as_ptr(),
                key.len() as u32,
                0.0,
                MAX_REQUEST_TIMEOUT_MS,
            )
        };
        Some(value)
    }

    fn boolean(&self, key: &str, name: &'static str) -> Option<bool> {
        let value = boxed(self.get(key));
        if value.is_undefined() {
            return None;
        }
        if !value.is_bool() {
            invalid_type(f64::from_bits(value.bits()), name, "of type boolean");
        }
        Some(value.to_bool())
    }
}

fn optional_number(value: f64, name: &'static str) -> Option<f64> {
    if boxed(value).is_undefined() {
        return None;
    }
    if !boxed(value).is_number() {
        invalid_type(value, name, "of type number");
    }
    Some(value)
}

// A truthy listener goes to the receiver's current on method unchanged.
// The inherited on validates it. An override may accept it or throw first.
// The finish callback reads unique_headers only after registering listeners.
pub(super) fn with_options<R>(
    receiver: f64,
    first: f64,
    second: f64,
    finish: impl FnOnce(Receiver, HttpServer, TransientRootedNanbox, &Options) -> R,
) -> R {
    let scope = TransientRootScope::enter();
    let receiver = Receiver(scope.root_nanbox(receiver));
    let first = scope.root_nanbox(first);
    let second = scope.root_nanbox(second);
    let undefined = f64::from_bits(JsValue::UNDEFINED.bits());
    let (options, listener) = if callable(first.get()) {
        (undefined, first)
    } else if boxed(first.get()).is_null() || boxed(first.get()).is_undefined() {
        (undefined, second)
    } else {
        // Node validateObject checks IsArray before typeof (a revoked
        // proxy throws from IsArray).
        if boxed(unsafe { js_array_is_array(first.get()) }).to_bool()
            || unsafe { js_value_typeof_tag(first.get()) } != 1
        {
            invalid_type(first.get(), "options", "of type object");
        }
        (first.get(), second)
    };
    let options = Options(scope.root_nanbox(options));
    let incoming = scope.root_nanbox(unsafe { js_http_option_incoming_message(options.0.get()) });
    receiver.symbol(
        js_http_server_incoming_key,
        if truthy(incoming.get()) {
            incoming.get()
        } else {
            unsafe { js_http_default_incoming_message() }
        },
    );
    let response = scope.root_nanbox(unsafe { js_http_option_server_response(options.0.get()) });
    receiver.symbol(
        js_http_server_response_key,
        if truthy(response.get()) {
            response.get()
        } else {
            unsafe { js_http_default_server_response() }
        },
    );
    receiver.set(
        "maxHeaderSize",
        options.integer("maxHeaderSize").unwrap_or(undefined),
    );
    let optimize = options.boolean("optimizeEmptyRequests", "options.optimizeEmptyRequests");
    receiver.symbol(
        js_http_server_optimize_key,
        word(JsValue::from_bool(optimize.unwrap_or(false))),
    );
    let insecure = options.boolean("insecureHTTPParser", "options.insecureHTTPParser");
    receiver.set(
        "insecureHTTPParser",
        insecure.map_or(undefined, |v| word(JsValue::from_bool(v))),
    );
    let validation = scope.root_nanbox(options.get("httpValidation"));
    if !boxed(validation.get()).is_undefined() {
        unsafe { js_http_check_validation_mode(validation.get(), insecure.is_some()) };
    }
    receiver.set("httpValidation", validation.get());

    let request_timeout = options.integer("requestTimeout").unwrap_or(300_000.0);
    receiver.set("requestTimeout", request_timeout);
    let supplied_headers = options.integer("headersTimeout");
    let headers_timeout = supplied_headers.unwrap_or_else(|| {
        let n = unsafe { js_number_from_value(receiver.get(b"requestTimeout")) };
        if n.is_nan() {
            n
        } else {
            n.min(60_000.0)
        }
    });
    receiver.set("headersTimeout", headers_timeout);
    if truthy(unsafe { js_rel_gt(receiver.get(b"requestTimeout"), 0.0) })
        && truthy(unsafe { js_rel_gt(receiver.get(b"headersTimeout"), 0.0) })
    {
        let headers = scope.root_nanbox(receiver.get(b"headersTimeout"));
        let request = receiver.get(b"requestTimeout");
        if truthy(unsafe { js_rel_gt(headers.get(), request) }) {
            unsafe { js_http_headers_timeout_range(supplied_headers.unwrap_or(undefined)) };
        }
    }

    let keep_alive_timeout = options.integer("keepAliveTimeout").unwrap_or(5_000.0);
    receiver.set("keepAliveTimeout", keep_alive_timeout);
    let keep_alive_timeout_buffer = options.integer("keepAliveTimeoutBuffer").unwrap_or(1_000.0);
    receiver.set("keepAliveTimeoutBuffer", keep_alive_timeout_buffer);
    receiver.set(
        "connectionsCheckingInterval",
        options
            .integer("connectionsCheckingInterval")
            .unwrap_or(30_000.0),
    );
    let require_host = options
        .boolean("requireHostHeader", "options.requireHostHeader")
        .unwrap_or(true);
    receiver.set("requireHostHeader", word(JsValue::from_bool(require_host)));
    let join = options.boolean("joinDuplicateHeaders", "options.joinDuplicateHeaders");
    receiver.set(
        "joinDuplicateHeaders",
        join.map_or(undefined, |v| word(JsValue::from_bool(v))),
    );
    let reject_body = options
        .boolean(
            "rejectNonStandardBodyWrites",
            "options.rejectNonStandardBodyWrites",
        )
        .unwrap_or(false);
    receiver.set(
        "rejectNonStandardBodyWrites",
        word(JsValue::from_bool(reject_body)),
    );
    let upgrade = unsafe { js_http_option_should_upgrade(options.0.get()) };
    let upgrade = if boxed(upgrade).is_undefined() {
        unsafe { js_http_default_should_upgrade() }
    } else {
        if !callable(upgrade) {
            invalid_type(upgrade, "options.shouldUpgradeCallback", "of type function");
        }
        upgrade
    };
    receiver.set("shouldUpgradeCallback", upgrade);

    let no_delay = options.get("noDelay");
    let no_delay = boxed(no_delay).is_null() || boxed(no_delay).is_undefined() || truthy(no_delay);
    let keep_alive = truthy(options.get("keepAlive"));
    let delay = scope.root_nanbox(options.get("keepAliveInitialDelay"));
    let high_water = scope.root_nanbox(options.get("highWaterMark"));
    unsafe { js_event_emitter_subclass_init(receiver.value(), undefined) };
    let delay = optional_number(delay.get(), "options.keepAliveInitialDelay").unwrap_or(0.0);
    let high_water = optional_number(high_water.get(), "options.highWaterMark");
    let high_water = high_water
        .filter(|n| !(*n < 0.0))
        .unwrap_or_else(|| unsafe { js_node_stream_get_default_hwm(undefined) });
    let delay = ((delay.max(0.0) / 1000.0).trunc() % 4294967296.0) as u32 as i32 as f64;
    receiver.set("_connections", 0.0);
    receiver.symbol(js_http_server_async_id_key, -1.0);
    receiver.set("_handle", word(JsValue::NULL));
    receiver.set("_usingWorkers", word(JsValue::FALSE));
    receiver.set(
        "_workers",
        word(JsValue::from_object_ptr(unsafe {
            perry_ffi::js_array_alloc(0)
        })),
    );
    receiver.set("_unref", word(JsValue::FALSE));
    receiver.set("_listeningId", 1.0);
    receiver.set("allowHalfOpen", word(JsValue::TRUE));
    receiver.set("pauseOnConnect", word(JsValue::FALSE));
    receiver.set("noDelay", word(JsValue::from_bool(no_delay)));
    receiver.set("keepAlive", word(JsValue::from_bool(keep_alive)));
    receiver.set("keepAliveInitialDelay", delay);
    receiver.set("highWaterMark", high_water);

    let mut server = HttpServer::with_handler(0);
    server.request_timeout = request_timeout;
    server.headers_timeout = headers_timeout;
    server.keep_alive_timeout = keep_alive_timeout;
    server.keep_alive_timeout_buffer = keep_alive_timeout_buffer;
    server.reject_non_standard_body_writes = reject_body;
    server.no_delay = no_delay;
    server.keep_alive = keep_alive;
    server.keep_alive_initial_delay = delay;
    finish(receiver, server, listener, &options)
}

#[test]
fn reject_body_option_defaults_and_explicit_values() {
    crate::test_runtime::initialize();
    unsafe { crate::server::native_dispatch::js_ext_http_nm_install() };
    let roots = TransientRootScope::enter();
    let undefined = f64::from_bits(JsValue::UNDEFINED.bits());
    let read = |options| {
        let options = roots.root_nanbox(options);
        let owner = word(perry_ffi::alloc_object());
        with_options(
            owner,
            options.get(),
            undefined,
            |_, server, listener, options| {
                assert!(boxed(options.unique_headers()).is_null());
                assert!(boxed(listener.get()).is_undefined());
                server.reject_non_standard_body_writes
            },
        )
    };
    assert!(!read(undefined));
    let empty = roots.root_nanbox(f64::from_bits(perry_ffi::alloc_object().bits()));
    assert!(!read(empty.get()));
    for (value, expected) in [
        (JsValue::UNDEFINED, false),
        (JsValue::TRUE, true),
        (JsValue::FALSE, false),
    ] {
        let options = perry_ffi::alloc_null_proto_object(&[("rejectNonStandardBodyWrites", value)]);
        let options = roots.root_nanbox(f64::from_bits(options.bits()));
        assert_eq!(read(options.get()), expected);
    }
}
