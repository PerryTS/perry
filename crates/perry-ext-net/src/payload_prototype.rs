//! Ordinary Socket and Server prototype methods. There is no handle dispatcher.

use super::{payload_socket as socket, payload_transport as p};
use perry_ffi::native_payload::{PayloadMiss, PayloadPrototype};
use perry_ffi::{JsThis, JsValue, RawClosureHeader, TransientRootScope};
use std::ffi::c_void;

pub(crate) fn throw_miss<T>(miss: PayloadMiss) -> T {
    #[cfg(panic = "abort")]
    unsafe extern "C" {
        fn js_throw_error_with_code(
            msg: *const u8,
            msg_len: usize,
            code: *const u8,
            code_len: usize,
            kind: i32,
        ) -> !;
    }
    #[cfg(not(panic = "abort"))]
    unsafe extern "C-unwind" {
        fn js_throw_error_with_code(
            msg: *const u8,
            msg_len: usize,
            code: *const u8,
            code_len: usize,
            kind: i32,
        ) -> !;
    }
    let _scope = TransientRootScope::enter();
    let text = match miss {
        PayloadMiss::Foreign => "Illegal receiver",
        PayloadMiss::Closed => "Native payload is closed",
    };
    unsafe { js_throw_error_with_code(text.as_ptr(), text.len(), std::ptr::null(), 0, 1) }
}

unsafe extern "C" {
    fn js_server_install_async_dispose(proto: f64, http: bool);
    fn js_node_stream_method_on(owner: i64, event: f64, callback: f64) -> f64;
    fn js_node_stream_method_once(owner: i64, event: f64, callback: f64) -> f64;
    fn js_node_stream_method_prepend_listener(owner: i64, event: f64, callback: f64) -> f64;
    fn js_node_stream_method_prepend_once_listener(owner: i64, event: f64, callback: f64) -> f64;
}

macro_rules! method0 {
    ($name:ident, $body:expr_2021) => {
        unsafe extern "C" fn $name(_: *const RawClosureHeader, this: JsThis) -> f64 {
            $body(this.as_f64())
        }
    };
}
macro_rules! method1 {
    ($name:ident, $body:expr_2021) => {
        unsafe extern "C" fn $name(_: *const RawClosureHeader, this: JsThis, a: f64) -> f64 {
            $body(this.as_f64(), a)
        }
    };
}
macro_rules! method3 {
    ($name:ident, $body:expr_2021) => {
        unsafe extern "C" fn $name(
            _: *const RawClosureHeader,
            this: JsThis,
            a: f64,
            b: f64,
            c: f64,
        ) -> f64 {
            $body(this.as_f64(), a, b, c)
        }
    };
}
method3!(connect, socket::connect);
method3!(write, socket::write);
method3!(end, socket::end);
unsafe extern "C" fn destroy(
    _: *const RawClosureHeader,
    this: JsThis,
    error: f64,
    callback: f64,
) -> f64 {
    if !socket::is_callback(callback) {
        return socket::destroy(this.as_f64(), error);
    }
    let scope = TransientRootScope::enter();
    let [owner, error, callback] =
        [this.as_f64(), error, callback].map(|value| scope.root_nanbox(value));
    let destroyed = socket::get(owner.get(), "destroyed");
    let destroyed = JsValue::from_bits(destroyed.to_bits()).to_bool();
    socket::destroy(owner.get(), error.get());
    perry_ffi::call_destroy_callback(callback.get(), destroyed, error.get());
    owner.get()
}
unsafe extern "C" fn destroy_soon(_: *const RawClosureHeader, this: JsThis) -> f64 {
    socket::destroy_soon(this.as_f64())
}
method1!(read, socket::read);
unsafe extern "C" fn unshift(
    _: *const RawClosureHeader,
    this: JsThis,
    chunk: f64,
    encoding: f64,
) -> f64 {
    super::payload_unshift::unshift(this.as_f64(), chunk, encoding)
}
method0!(cork, |owner| {
    socket::cork(owner, false);
    p::undefined()
});
method0!(uncork, |owner| {
    socket::cork(owner, true);
    p::undefined()
});
method0!(reference, |owner| socket::set_ref(owner, true));
method0!(unreference, |owner| socket::set_ref(owner, false));
method0!(pause, |owner| socket::set_paused(owner, true));
method0!(resume, |owner| socket::set_paused(owner, false));
method0!(reset_destroy, super::payload_reset::reset_and_destroy);
method0!(address, socket::address);
method1!(encoding, socket::set_encoding);
method1!(default_encoding, socket::set_default_encoding);
method1!(tos, socket::set_tos);
method0!(get_tos, |owner| socket::get(owner, "typeOfService"));
unsafe extern "C" fn listen(_: *const RawClosureHeader, this: JsThis, rest: f64) -> f64 {
    // The rest parameter is an array allocated by the call ABI. Copy the
    // arguments before dispatch, which may allocate or call back into JS.
    let array = JsValue::from_bits(rest.to_bits()).as_pointer();
    let args: Vec<_> = (0..unsafe { perry_ffi::js_array_length(array) })
        .map(|index| f64::from_bits(unsafe { perry_ffi::js_array_get(array, index) }.bits()))
        .collect();
    super::payload_server::listen(this.as_f64(), &args)
}
// The server methods are plain functions: the realm reader resolves each
// declared body by name, and sees no function a macro arm generates.
unsafe extern "C" fn close_server(_: *const RawClosureHeader, this: JsThis, a: f64) -> f64 {
    super::payload_server::close(this.as_f64(), a)
}
unsafe extern "C" fn server_address(_: *const RawClosureHeader, this: JsThis) -> f64 {
    super::payload_server::address(this.as_f64())
}
unsafe extern "C" fn connections(_: *const RawClosureHeader, this: JsThis, a: f64) -> f64 {
    super::payload_server::get_connections(this.as_f64(), a)
}
unsafe extern "C" fn server_reference(_: *const RawClosureHeader, this: JsThis) -> f64 {
    super::payload_server::set_ref(this.as_f64(), true)
}
unsafe extern "C" fn server_unreference(_: *const RawClosureHeader, this: JsThis) -> f64 {
    super::payload_server::set_ref(this.as_f64(), false)
}
method3!(keep_alive, |owner, _, _, _| {
    socket::link(owner);
    owner
});
method1!(no_delay, |owner, _| {
    socket::link(owner);
    owner
});

unsafe extern "C" fn timeout(
    _: *const RawClosureHeader,
    this: JsThis,
    ms: f64,
    callback: f64,
) -> f64 {
    socket::set_timeout(this.as_f64(), ms, callback)
}
unsafe extern "C" fn pipe(
    _: *const RawClosureHeader,
    this: JsThis,
    dest: f64,
    options: f64,
) -> f64 {
    super::payload_pipe::pipe(this.as_f64(), dest, options)
}
unsafe extern "C" fn unpipe(_: *const RawClosureHeader, this: JsThis, dest: f64) -> f64 {
    super::payload_pipe::unpipe(this.as_f64(), dest)
}

macro_rules! add_listener {
    ($name:ident, $runtime:ident) => {
        unsafe extern "C" fn $name(
            _: *const RawClosureHeader,
            this: JsThis,
            event: f64,
            callback: f64,
        ) -> f64 {
            unsafe {
                let scope = TransientRootScope::enter();
                let owner = scope.root_nanbox(this.as_f64());
                let event = scope.root_nanbox(event);
                let callback = scope.root_nanbox(callback);
                socket::link(owner.get());
                $runtime(p::raw_owner(owner.get()), event.get(), callback.get());
                match crate::jsvalue_to_owned_string(event.get()).as_deref() {
                    Some("data") => socket::flow(owner.get()),
                    Some("readable") => socket::readable_listener(owner.get()),
                    _ => {}
                }
                owner.get()
            }
        }
    };
}
add_listener!(on, js_node_stream_method_on);
add_listener!(once, js_node_stream_method_once);
add_listener!(prepend, js_node_stream_method_prepend_listener);
add_listener!(prepend_once, js_node_stream_method_prepend_once_listener);

macro_rules! socket_getters {
    ($($name:ident => $key:literal),+ $(,)?) => { $(method0!($name, |owner| socket::get(owner, $key));)+ };
}
socket_getters!(
    destroyed => "destroyed", connecting => "connecting", pending => "pending",
    writable => "writable", readable => "readable", writable_ended => "writableEnded",
    readable_ended => "readableEnded", writable_finished => "writableFinished",
    need_drain => "writableNeedDrain", bytes_read => "bytesRead", bytes_written => "bytesWritten",
    length => "writableLength", buffer_size => "bufferSize", corked => "writableCorked",
    hwm => "writableHighWaterMark", read_hwm => "readableHighWaterMark", timeout_value => "timeout",
    tos_value => "typeOfService", ready_state => "readyState", readable_encoding => "readableEncoding",
    local_address => "localAddress", local_port => "localPort", local_family => "localFamily",
    remote_address => "remoteAddress", remote_port => "remotePort", remote_family => "remoteFamily",
    readable_state => "_readableState", writable_state => "_writableState",
    flowing => "readableFlowing", closed => "closed", writable_object_mode => "writableObjectMode",
    readable_object_mode => "readableObjectMode", readable_length => "readableLength",
    errored => "errored", readable_aborted => "readableAborted",
    readable_did_read => "readableDidRead"
);
method0!(is_paused, |owner| socket::get(owner, "isPaused"));
unsafe extern "C" fn listening(_: *const RawClosureHeader, this: JsThis) -> f64 {
    super::payload_server::get(this.as_f64(), "listening")
}

method0!(tls_encrypted, |owner| p::record_get(
    socket::state(owner),
    "encrypted"
));
method0!(tls_authorized, |owner| p::record_get(
    socket::state(owner),
    "authorized"
));
method0!(tls_servername, |owner| p::record_get(
    socket::state(owner),
    "servername"
));
method0!(tls_alpn, |owner| p::record_get(
    socket::state(owner),
    "alpnProtocol"
));
method0!(tls_auth_error, |owner| p::record_get(
    socket::state(owner),
    "authorizationError"
));
method0!(tls_cipher, |owner| p::record_get(
    socket::state(owner),
    "cipher"
));
method0!(tls_protocol, |owner| {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(owner);
    let state = scope.root_nanbox(socket::state(owner.get()));
    if JsValue::from_bits(p::record_get(state.get(), "destroyed").to_bits()).to_bool() {
        f64::from_bits(JsValue::NULL.bits())
    } else {
        p::record_get(state.get(), "protocol")
    }
});
method0!(tls_session_reused, |owner| {
    let reused = p::record_get(socket::state(owner), "sessionReused");
    f64::from_bits(JsValue::from_bool(JsValue::from_bits(reused.to_bits()).to_bool()).bits())
});
method0!(tls_session, |owner| {
    socket::link(owner);
    unsafe { js_tls_client_session(p::raw_owner(owner)) }
});
unsafe extern "C" {
    fn js_tls_client_session(owner: i64) -> f64;
    fn js_tls_client_certificate(owner: i64, own: i32, detailed: f64) -> f64;
    fn js_tls_client_export_keying_material(
        owner: i64,
        length: f64,
        label: f64,
        context: f64,
    ) -> f64;
}
method1!(tls_peer_certificate, |owner, detailed| {
    socket::link(owner);
    unsafe { js_tls_client_certificate(p::raw_owner(owner), 0, detailed) }
});
method0!(tls_own_certificate, |owner| {
    socket::link(owner);
    unsafe { js_tls_client_certificate(p::raw_owner(owner), 1, p::undefined()) }
});
method3!(tls_export, |owner, length, label, context| {
    socket::link(owner);
    unsafe { js_tls_client_export_keying_material(p::raw_owner(owner), length, label, context) }
});
method1!(tls_max_fragment, |owner, size| {
    let set = super::payload_tls::set_max_fragment(owner, size);
    f64::from_bits(JsValue::from_bool(set).bits())
});
// The TLS library gives neither side's Finished message.
method0!(tls_finished, |owner| {
    socket::link(owner);
    p::undefined()
});
unsafe extern "C" fn tls_upgrade(
    _: *const RawClosureHeader,
    this: JsThis,
    name: f64,
    verify: f64,
) -> f64 {
    unsafe {
        let scope = TransientRootScope::enter();
        let owner = scope.root_nanbox(this.as_f64());
        let verify = scope.root_nanbox(verify);
        let name = scope.root_nanbox(name);
        let name = crate::jsvalue_to_owned_string(name.get()).unwrap_or_default();
        let name = scope.root_addr(perry_ffi::alloc_string(&name).as_raw() as i64);
        p::boxed_addr(crate::js_net_socket_upgrade_tls(
            p::raw_owner(owner.get()),
            name.get(),
            if JsValue::from_bits(verify.get().to_bits()).is_undefined() {
                1.0
            } else {
                if JsValue::from_bits(verify.get().to_bits()).to_bool() {
                    1.0
                } else {
                    0.0
                }
            },
        ) as i64)
    }
}

macro_rules! methods {
    ($proto:ident; $($name:literal => $fn:ident / $arity:tt / $length:literal),+ $(,)?) => {
        $($proto.method($name, perry_ffi::js_function_info!($fn, $arity; with_flags(perry_ffi::FN_BUILTIN)), $length);)+
    };
}
macro_rules! getters {
    ($proto:ident; $($name:literal => $fn:ident),+ $(,)?) => {
        $($proto.getter($name, perry_ffi::js_function_info!($fn, 0; with_flags(perry_ffi::FN_BUILTIN)));)+
    };
}

pub(crate) unsafe extern "C" fn install_socket(raw: *mut c_void) {
    unsafe {
        let mut proto = PayloadPrototype::from_raw(raw);
        // The canonical net.Socket constructor already links this prototype to
        // Duplex.prototype. Keep that exact chain and its EventEmitter parent.
        proto.method("connect", perry_ffi::fn_info!(#[realm("node:net.Socket.prototype.connect", effects = {
                reads(field(arg(0), path), field(arg(0), port), field(arg(0), host), field(arg(0), hostname), field(arg(0), lookup), field(arg(0), family), field(arg(0), autoSelectFamily), field(arg(0), autoSelectFamilyAttemptTimeout));
                bind(last_arg);
                when(local(0), callable, {
                    calls(native("node:events.EventEmitter.prototype.once"), this = this, args = [str("connect"), local(0)]);
                });
                calls(field(this, emit), this = this, args = [str("lookup"), prim(null | undefined) | fresh(Error.prototype), prim(str | undefined), prim(num | undefined), prim(str)], throws = host);
                calls(field(this, emit), this = this, args = [str("connectionAttempt"), prim(str), prim(num), prim(num)], throws = host);
                calls(field(this, emit), this = this, args = [str("connectionAttemptFailed"), prim(str), prim(num), prim(num), fresh(Error.prototype, fields = {code: prim(str), errno: prim(num | undefined), syscall: prim(str | undefined), address: prim(str | undefined), port: prim(num | undefined)})], throws = host);
                calls(field(this, emit), this = this, args = [str("connectionAttemptTimeout"), prim(str), prim(num), prim(num)], throws = host);
                calls(field(this, emit), this = this, args = [str("connect")], throws = host);
                calls(field(this, emit), this = this, args = [str("ready")], throws = host);
                calls(field(this, emit), this = this, args = [str("data"), prim(str) | fresh(Buffer.prototype)], throws = host);
                calls(field(this, emit), this = this, args = [str("readable")], throws = host);
                calls(field(this, emit), this = this, args = [str("end")], throws = host);
                reads(field(this, allowHalfOpen));
                calls(field(this, emit), this = this, args = [str("prefinish")], throws = host);
                calls(field(this, emit), this = this, args = [str("finish")], throws = host);
                calls(field(this, emit), this = this, args = [str("error"), fresh(Error.prototype, fields = {code: prim(str), errno: prim(num | undefined), syscall: prim(str | undefined), address: prim(str | undefined), port: prim(num | undefined)})], throws = host);
                calls(field(this, emit), this = this, args = [str("close"), prim(bool)], throws = host);
                throws(fresh(TypeError.prototype) | fresh(RangeError.prototype));
                returns(this)
            })] reference export crate::payload_prototype::connect, 3; with_length(0), with_flags(perry_ffi::FN_BUILTIN)), 0);
        proto.method("write", perry_ffi::fn_info!(#[realm("node:net.Socket.prototype.write", effects = {
                calls(field(this, emit), this = this, args = [str("drain")], throws = host);
                calls(field(this, emit), this = this, args = [str("error"), fresh(Error.prototype, fields = {code: prim(str), errno: prim(num | undefined), syscall: prim(str | undefined), address: prim(str | undefined), port: prim(num | undefined)})], throws = host);
                calls(field(this, emit), this = this, args = [str("close"), prim(bool)], throws = host);
                calls(field(this, emit), this = this, args = [str("close")], throws = host);
                returns(prim(bool))
            })] reference export crate::payload_prototype::write, 3; with_length(3), with_flags(perry_ffi::FN_BUILTIN)), 3);
        proto.method("end", perry_ffi::fn_info!(#[realm("node:net.Socket.prototype.end", effects = {
                calls(field(this, emit), this = this, args = [str("drain")], throws = host);
                calls(field(this, emit), this = this, args = [str("prefinish")], throws = host);
                calls(field(this, emit), this = this, args = [str("finish")], throws = host);
                calls(field(this, emit), this = this, args = [str("error"), fresh(Error.prototype, fields = {code: prim(str), errno: prim(num | undefined), syscall: prim(str | undefined), address: prim(str | undefined), port: prim(num | undefined)})], throws = host);
                calls(field(this, emit), this = this, args = [str("close"), prim(bool)], throws = host);
                calls(field(this, emit), this = this, args = [str("close")], throws = host);
                returns(this)
            })] reference export crate::payload_prototype::end, 3; with_length(3), with_flags(perry_ffi::FN_BUILTIN)), 3);
        proto.method("destroy", perry_ffi::fn_info!(#[realm("node:net.Socket.prototype.destroy", effects = {
                calls(field(this, emit), this = this, args = [str("connectionAttemptFailed"), prim(str), prim(num), prim(num), fresh(Error.prototype, fields = {code: prim(str), errno: prim(num | undefined), syscall: prim(str | undefined), address: prim(str | undefined), port: prim(num | undefined)})], throws = host);
                calls(field(this, emit), this = this, args = [str("error"), arg(0)], throws = host);
                calls(field(this, emit), this = this, args = [str("error"), fresh(Error.prototype, fields = {code: prim(str), errno: prim(num | undefined), syscall: prim(str | undefined), address: prim(str | undefined), port: prim(num | undefined)})], throws = host);
                calls(field(this, emit), this = this, args = [str("close"), prim(bool)], throws = host);
                calls(field(this, emit), this = this, args = [str("close")], throws = host);
                returns(this)
            })] reference export crate::payload_prototype::destroy, 2; with_length(2), with_flags(perry_ffi::FN_BUILTIN)), 2);
        proto.method("destroySoon", perry_ffi::fn_info!(#[realm("node:net.Socket.prototype.destroySoon", effects = {
                calls(field(this, emit), this = this, args = [str("prefinish")], throws = host);
                calls(field(this, emit), this = this, args = [str("finish")], throws = host);
                calls(field(this, emit), this = this, args = [str("error"), fresh(Error.prototype, fields = {code: prim(str), errno: prim(num | undefined), syscall: prim(str | undefined), address: prim(str | undefined), port: prim(num | undefined)})], throws = host);
                calls(field(this, emit), this = this, args = [str("close"), prim(bool)], throws = host);
                calls(field(this, emit), this = this, args = [str("close")], throws = host);
                returns(prim(undefined))
            })] reference export crate::payload_prototype::destroy_soon, 0; with_length(0), with_flags(perry_ffi::FN_BUILTIN)), 0);
        proto.method("resetAndDestroy", perry_ffi::fn_info!(#[realm("node:net.Socket.prototype.resetAndDestroy", effects = {
                calls(field(this, emit), this = this, args = [str("connectionAttemptFailed"), prim(str), prim(num), prim(num), fresh(Error.prototype, fields = {code: prim(str), errno: prim(num | undefined), syscall: prim(str | undefined), address: prim(str | undefined), port: prim(num | undefined)})], throws = host);
                calls(field(this, emit), this = this, args = [str("error"), fresh(Error.prototype, fields = {code: prim(str), errno: prim(num | undefined), syscall: prim(str | undefined), address: prim(str | undefined), port: prim(num | undefined)})], throws = host);
                calls(field(this, emit), this = this, args = [str("close"), prim(bool)], throws = host);
                calls(field(this, emit), this = this, args = [str("close")], throws = host);
                returns(this)
            })] reference export crate::payload_prototype::reset_destroy, 0; with_length(0), with_flags(perry_ffi::FN_BUILTIN)), 0);
        proto.method("read", perry_ffi::fn_info!(#[realm("node:net.Socket.prototype.read", effects = {
                calls(field(this, emit), this = this, args = [str("data"), prim(str) | fresh(Buffer.prototype)], throws = host);
                calls(field(this, emit), this = this, args = [str("end")], throws = host);
                calls(field(this, emit), this = this, args = [str("prefinish")], throws = host);
                calls(field(this, emit), this = this, args = [str("finish")], throws = host);
                calls(field(this, emit), this = this, args = [str("close"), prim(bool)], throws = host);
                returns(prim(str | null) | fresh(Buffer.prototype))
            })] reference export crate::payload_prototype::read, 1; with_length(1), with_flags(perry_ffi::FN_BUILTIN)), 1);
        proto.method("unshift", perry_ffi::fn_info!(#[realm("node:net.Socket.prototype.unshift", effects = {
                calls(field(this, emit), this = this, args = [str("data"), prim(str) | fresh(Buffer.prototype)], throws = host);
                calls(field(this, emit), this = this, args = [str("readable")], throws = host);
                calls(field(this, emit), this = this, args = [str("error"), fresh(Error.prototype, fields = {code: prim(str)}) | fresh(TypeError.prototype, fields = {code: prim(str)})], throws = host);
                calls(field(this, emit), this = this, args = [str("close"), prim(bool)], throws = host);
                throws(fresh(TypeError.prototype));
                returns(prim(bool))
            })] reference export crate::payload_prototype::unshift, 2; with_length(2), with_flags(perry_ffi::FN_BUILTIN)), 2);
        methods!(proto; "cork" => cork/0/0);
        proto.method("uncork", perry_ffi::fn_info!(#[realm("node:net.Socket.prototype.uncork", effects = {
                calls(field(this, emit), this = this, args = [str("drain")], throws = host);
                calls(field(this, emit), this = this, args = [str("error"), fresh(Error.prototype, fields = {code: prim(str), errno: prim(num | undefined), syscall: prim(str | undefined), address: prim(str | undefined), port: prim(num | undefined)})], throws = host);
                calls(field(this, emit), this = this, args = [str("close"), prim(bool)], throws = host);
                returns(prim(undefined))
            })] reference export crate::payload_prototype::uncork, 0; with_length(0), with_flags(perry_ffi::FN_BUILTIN)), 0);
        methods!(proto; "ref" => reference/0/0);
        methods!(proto; "unref" => unreference/0/0);
        proto.method("pause", perry_ffi::fn_info!(#[realm("node:net.Socket.prototype.pause", effects = {
                calls(field(this, emit), this = this, args = [str("pause")], throws = host);
                returns(this)
            })] reference export crate::payload_prototype::pause, 0; with_length(0), with_flags(perry_ffi::FN_BUILTIN)), 0);
        proto.method("resume", perry_ffi::fn_info!(#[realm("node:net.Socket.prototype.resume", effects = {
                calls(field(this, emit), this = this, args = [str("resume")], throws = host);
                calls(field(this, emit), this = this, args = [str("data"), prim(str) | fresh(Buffer.prototype)], throws = host);
                calls(field(this, emit), this = this, args = [str("readable")], throws = host);
                calls(field(this, emit), this = this, args = [str("end")], throws = host);
                calls(field(this, emit), this = this, args = [str("prefinish")], throws = host);
                calls(field(this, emit), this = this, args = [str("finish")], throws = host);
                calls(field(this, emit), this = this, args = [str("close"), prim(bool)], throws = host);
                returns(this)
            })] reference export crate::payload_prototype::resume, 0; with_length(0), with_flags(perry_ffi::FN_BUILTIN)), 0);
        methods!(proto; "isPaused" => is_paused/0/0);
        methods!(proto; "address" => address/0/0);
        proto.method("setTimeout", perry_ffi::fn_info!(#[realm("node:net.Socket.prototype.setTimeout", effects = {
                bind(arg(1));
                when(local(0), callable, {
                    calls(native("node:events.EventEmitter.prototype.once"), this = this, args = [str("timeout"), local(0)]);
                });
                calls(field(this, emit), this = this, args = [str("timeout")], throws = host);
                throws(fresh(TypeError.prototype) | fresh(RangeError.prototype));
                returns(this)
            })] reference export crate::payload_prototype::timeout, 2; with_length(2), with_flags(perry_ffi::FN_BUILTIN)), 2);
        methods!(proto; "setEncoding" => encoding/1/1);
        methods!(proto; "setDefaultEncoding" => default_encoding/1/1);
        methods!(proto; "setTypeOfService" => tos/1/1);
        methods!(proto; "getTypeOfService" => get_tos/0/0);
        methods!(proto; "setNoDelay" => no_delay/1/0);
        methods!(proto; "setKeepAlive" => keep_alive/3/0);
        proto.method("pipe", perry_ffi::fn_info!(#[realm("node:net.Socket.prototype.pipe", effects = {
                calls(field(arg(0), emit), this = arg(0), args = [str("pipe"), this], throws = host);
                calls(field(this, emit), this = this, args = [str("resume")], throws = host);
                calls(field(this, emit), this = this, args = [str("data"), prim(str) | fresh(Buffer.prototype)], throws = host);
                calls(field(this, emit), this = this, args = [str("pause")], throws = host);
                returns(arg(0))
            })] reference export crate::payload_prototype::pipe, 2; with_length(2), with_flags(perry_ffi::FN_BUILTIN)), 2);
        proto.method("unpipe", perry_ffi::fn_info!(#[realm("node:net.Socket.prototype.unpipe", effects = {
                calls(field(arg(0), emit), this = arg(0), args = [str("unpipe"), this, fresh(null, fields = {hasUnpiped: prim(bool)})], throws = host);
                returns(this)
            })] reference export crate::payload_prototype::unpipe, 1; with_length(1), with_flags(perry_ffi::FN_BUILTIN)), 1);
        let on_info = perry_ffi::fn_info!(#[realm("node:net.Socket.prototype.on", effects = {
                calls(native("node:events.EventEmitter.prototype.addListener"), this = this, args = [arg(0), arg(1)]);
                calls(field(this, emit), this = this, args = [str("resume")], throws = host);
                calls(field(this, emit), this = this, args = [str("readable")], throws = host);
                calls(field(this, emit), this = this, args = [str("data"), prim(str) | fresh(Buffer.prototype)], throws = host);
                returns(this)
            })] reference export crate::payload_prototype::on, 2; with_length(2), with_flags(perry_ffi::FN_BUILTIN));
        proto.method("on", on_info, 2);
        proto.method("addListener", on_info, 2);
        proto.method("once", perry_ffi::fn_info!(#[realm("node:net.Socket.prototype.once", effects = {
                calls(native("node:events.EventEmitter.prototype.once"), this = this, args = [arg(0), arg(1)]);
                calls(field(this, emit), this = this, args = [str("resume")], throws = host);
                calls(field(this, emit), this = this, args = [str("readable")], throws = host);
                calls(field(this, emit), this = this, args = [str("data"), prim(str) | fresh(Buffer.prototype)], throws = host);
                returns(this)
            })] reference export crate::payload_prototype::once, 2; with_length(2), with_flags(perry_ffi::FN_BUILTIN)), 2);
        proto.method("prependListener", perry_ffi::fn_info!(#[realm("node:net.Socket.prototype.prependListener", effects = {
                calls(native("node:events.EventEmitter.prototype.prependListener"), this = this, args = [arg(0), arg(1)]);
                calls(field(this, emit), this = this, args = [str("resume")], throws = host);
                calls(field(this, emit), this = this, args = [str("readable")], throws = host);
                calls(field(this, emit), this = this, args = [str("data"), prim(str) | fresh(Buffer.prototype)], throws = host);
                returns(this)
            })] reference export crate::payload_prototype::prepend, 2; with_length(2), with_flags(perry_ffi::FN_BUILTIN)), 2);
        proto.method("prependOnceListener", perry_ffi::fn_info!(#[realm("node:net.Socket.prototype.prependOnceListener", effects = {
                calls(native("node:events.EventEmitter.prototype.prependOnceListener"), this = this, args = [arg(0), arg(1)]);
                calls(field(this, emit), this = this, args = [str("resume")], throws = host);
                calls(field(this, emit), this = this, args = [str("readable")], throws = host);
                calls(field(this, emit), this = this, args = [str("data"), prim(str) | fresh(Buffer.prototype)], throws = host);
                returns(this)
            })] reference export crate::payload_prototype::prepend_once, 2; with_length(2), with_flags(perry_ffi::FN_BUILTIN)), 2);
        getters!(proto;
            "destroyed" => destroyed, "connecting" => connecting, "pending" => pending,
            "writable" => writable, "readable" => readable, "writableEnded" => writable_ended,
            "readableEnded" => readable_ended, "writableFinished" => writable_finished,
            "writableNeedDrain" => need_drain, "bytesRead" => bytes_read, "bytesWritten" => bytes_written,
            "writableLength" => length, "bufferSize" => buffer_size, "writableCorked" => corked,
            "writableHighWaterMark" => hwm, "readableHighWaterMark" => read_hwm,
            "timeout" => timeout_value, "typeOfService" => tos_value, "readyState" => ready_state,
            "readableEncoding" => readable_encoding, "localAddress" => local_address,
            "localPort" => local_port, "localFamily" => local_family, "remoteAddress" => remote_address,
            "remotePort" => remote_port, "remoteFamily" => remote_family,
            "_readableState" => readable_state, "_writableState" => writable_state,
            "readableFlowing" => flowing, "closed" => closed,
            "writableObjectMode" => writable_object_mode, "readableObjectMode" => readable_object_mode,
            "readableLength" => readable_length, "errored" => errored,
            "readableAborted" => readable_aborted, "readableDidRead" => readable_did_read
        );
        if let Some(install) = SOCKET_TLS_MEMBERS.get() {
            install(&mut proto);
        }
    }
}

/// The TLS members of a socket, which only a program that reaches TLS links:
/// the `tls` install (`js_ext_net_tls_install`) and a secure `http2` server
/// set this before any socket prototype exists, so a `net` or `child_process` program keeps
/// `net.Socket.prototype` as Node has it and links no TLS code through it.
static SOCKET_TLS_MEMBERS: std::sync::OnceLock<unsafe fn(&mut PayloadPrototype)> =
    std::sync::OnceLock::new();

pub fn enable_socket_tls_members() {
    let _ = SOCKET_TLS_MEMBERS.set(install_socket_tls);
}

/// `upgradeToTLS` (perry's own) and the TLSSocket introspection a TLS socket
/// answers. TLS sockets are this family's objects, so the members sit on its
/// prototype.
unsafe fn install_socket_tls(proto: &mut PayloadPrototype) {
    methods!(proto;
        "getProtocol" => tls_protocol/0/0, "getCipher" => tls_cipher/0/0,
        "getPeerCertificate" => tls_peer_certificate/1/0, "getCertificate" => tls_own_certificate/0/0,
        "getSession" => tls_session/0/0, "isSessionReused" => tls_session_reused/0/0,
        "exportKeyingMaterial" => tls_export/3/3, "getFinished" => tls_finished/0/0,
        "getPeerFinished" => tls_finished/0/0, "setMaxSendFragment" => tls_max_fragment/1/1,
        "upgradeToTLS" => tls_upgrade/2/2
    );
    getters!(proto;
        "encrypted" => tls_encrypted, "authorized" => tls_authorized,
        "servername" => tls_servername, "alpnProtocol" => tls_alpn,
        "authorizationError" => tls_auth_error
    );
}

unsafe extern "C" fn setup_listen_handle(
    _: *const RawClosureHeader,
    this: JsThis,
    address: f64,
    port: f64,
    _address_type: f64,
    backlog: f64,
    fd: f64,
    flags: f64,
) -> f64 {
    super::payload_server::setup_listen_handle(this.as_f64(), address, port, backlog, fd, flags);
    p::undefined()
}

unsafe extern "C" fn emit_close_if_drained(_: *const RawClosureHeader, this: JsThis) -> f64 {
    let scope = TransientRootScope::enter();
    let owner = scope.root_nanbox(this.as_f64());
    if !JsValue::from_bits(super::payload_server::get(owner.get(), "listening").to_bits()).to_bool()
        && p::own_get(owner.get(), "_connections") == 0.0
    {
        super::payload_events::queue_server(owner.get(), "close", None);
    }
    p::undefined()
}

unsafe extern "C" fn setup_worker(_: *const RawClosureHeader, this: JsThis, list: f64) -> f64 {
    super::payload_server::setup_worker(this.as_f64(), list);
    p::undefined()
}

pub(crate) unsafe extern "C" fn install_server(raw: *mut c_void) {
    unsafe {
        let mut proto = PayloadPrototype::from_raw(raw);
        let object = p::boxed_addr(raw as i64);
        // Server's JS methods are assigned to the prototype and enumerable.
        let mut method = |name: &str, info| {
            let function = perry_ffi::alloc_closure(info, 0);
            proto.data(name, p::boxed_addr(function as i64), true, true, true);
        };
        method(
            "_listen2",
            perry_ffi::fn_info!(#[realm("node:net.Server.prototype._listen2", effects = {
                calls(field(this, emit), this = this, args = [str("listening")], throws = host);
                reads(field(this, _connections), field(this, maxConnections));
                stores(prim(num) -> field(this, _connections));
                // Accept starts reads independently of listener registration. The connection
                // handler can replace emit on this child before the loop delivers its events.
                bind(fresh(node:net.Socket.prototype));
                calls(field(this, emit), this = this, args = [str("connection"), local(0)], throws = host);
                calls(field(local(0), emit), this = local(0), args = [str("data"), prim(str) | fresh(Buffer.prototype)], throws = host);
                calls(field(local(0), emit), this = local(0), args = [str("readable")], throws = host);
                calls(field(local(0), emit), this = local(0), args = [str("end")], throws = host);
                reads(field(local(0), allowHalfOpen));
                calls(field(local(0), emit), this = local(0), args = [str("prefinish")], throws = host);
                calls(field(local(0), emit), this = local(0), args = [str("finish")], throws = host);
                calls(field(local(0), emit), this = local(0), args = [str("error"), fresh(Error.prototype, fields = {
                    code: prim(str), errno: prim(num | undefined), syscall: prim(str | undefined),
                    address: prim(str | undefined), port: prim(num | undefined)})], throws = host);
                calls(field(local(0), emit), this = local(0), args = [str("close"), prim(bool)], throws = host);
                calls(field(this, emit), this = this, args = [str("drop"), fresh(null, fields = {
                    localAddress: prim(str), localPort: prim(num), localFamily: prim(str),
                    remoteAddress: prim(str), remotePort: prim(num), remoteFamily: prim(str)})], throws = host);
                calls(field(this, emit), this = this, args = [str("drop")], throws = host);
                calls(field(this, emit), this = this, args = [str("error"), fresh(Error.prototype, fields = {
                    code: prim(str), errno: prim(num | undefined), syscall: prim(str | undefined),
                    address: prim(str | null | undefined), port: prim(num | undefined)})], throws = host);
                // A transport error after accept-start also initiates close.
                calls(field(this, emit), this = this, args = [str("close")], throws = host);
                throws(fresh(TypeError.prototype) | fresh(RangeError.prototype));
                returns(prim(undefined))
            })] reference export crate::payload_prototype::setup_listen_handle, 6; with_length(6), with_flags(perry_ffi::FN_BUILTIN)),
        );
        method(
            "listen",
            perry_ffi::fn_info!(#[realm("node:net.Server.prototype.listen", effects = {
                calls(field(this, once), this = this, args = [str("listening"), last_arg], if_callable = 1);
                reads(field(arg(0), fd), field(arg(0), path), field(arg(0), host), field(arg(0), port),
                    field(arg(0), backlog), field(arg(0), exclusive),
                    field(arg(0), ipv6Only), field(arg(0), reusePort));
                bind(field(arg(0), signal));
                coerce(arg(0), ShallowInspect);
                // The signal closes this server, and 'close' forgets the signal.
                when(local(0), defined, {
                    calls(field(this, once), this = this, args = [str("close"), unknown]);
                    calls(field(this, close), this = this, args = []);
                });
                coerce(arg(1), ToPrimitive); coerce(arg(2), ToPrimitive);
                calls(field(this, _listen2), this = this, args = [prim(str | null), prim(num | null),
                    prim(num | null), prim(num | bool), prim(num | undefined), prim(num | undefined)]);
                // A cluster bind can fail before dispatch to the receiver's _listen2.
                calls(field(this, emit), this = this, args = [str("error"), fresh(Error.prototype, fields = {
                    code: prim(str), errno: prim(num), syscall: prim(str), address: prim(str),
                    port: prim(num | undefined)})], throws = host);
                throws(fresh(Error.prototype) | fresh(TypeError.prototype) | fresh(RangeError.prototype));
                returns(this)
            })] reference export crate::payload_prototype::listen, 1; with_rest(0), with_length(0), with_flags(perry_ffi::FN_BUILTIN)),
        );
        let getter = perry_ffi::alloc_closure(
            perry_ffi::fn_info!(#[realm("node:net.Server.prototype.listening.<get>")] reference export crate::payload_prototype::listening, 0; with_flags(perry_ffi::FN_BUILTIN)),
            0,
        );
        let descriptor = perry_ffi::alloc_null_proto_object(&[
            ("get", JsValue::from_object_ptr(getter)),
            ("enumerable", JsValue::TRUE),
            ("configurable", JsValue::TRUE),
        ]);
        unsafe extern "C" {
            fn js_object_define_property(obj: f64, key: f64, bag: f64) -> f64;
        }
        js_object_define_property(
            object,
            super::payload_events::string("listening"),
            f64::from_bits(descriptor.bits()),
        );
        method(
            "address",
            perry_ffi::fn_info!(#[realm("node:net.Server.prototype.address")] reference export crate::payload_prototype::server_address, 0; with_length(0), with_flags(perry_ffi::FN_BUILTIN)),
        );
        method(
            "getConnections",
            perry_ffi::fn_info!(#[realm("node:net.Server.prototype.getConnections")] reference export crate::payload_prototype::connections, 1; with_length(1), with_flags(perry_ffi::FN_BUILTIN)),
        );
        method(
            "close",
            perry_ffi::fn_info!(#[realm("node:net.Server.prototype.close", effects = {
                reads(field(this, _connections));
                bind(arg(0));
                when(local(0), callable, {
                    calls(native("node:events.EventEmitter.prototype.once"), this = this,
                        args = [str("close"), local(0)]);
                    // The not-running wrapper forwards an error to the callback.
                    calls(local(0), this = prim(undefined), args = [fresh(Error.prototype, fields = {code: prim(str)})], throws = host);
                });
                // A driver failure reports socket::error's own data fields.
                calls(field(this, emit), this = this, args = [str("error"), fresh(Error.prototype, fields = {
                    code: prim(str), errno: prim(num | undefined), syscall: prim(str | undefined)})], throws = host);
                calls(field(this, emit), this = this, args = [str("close")], throws = host);
                returns(this)
            })] reference export crate::payload_prototype::close_server, 1; with_length(1), with_flags(perry_ffi::FN_BUILTIN)),
        );
        method(
            "_emitCloseIfDrained",
            perry_ffi::fn_info!(#[realm("node:net.Server.prototype._emitCloseIfDrained", effects = {
                reads(field(this, _connections));
                calls(field(this, emit), this = this, args = [str("close")], throws = host);
                returns(prim(undefined))
            })] reference export crate::payload_prototype::emit_close_if_drained, 0; with_length(0), with_flags(perry_ffi::FN_BUILTIN)),
        );
        method(
            "_setupWorker",
            perry_ffi::fn_info!(#[realm("node:net.Server.prototype._setupWorker")] reference export crate::payload_prototype::setup_worker, 1; with_length(1), with_flags(perry_ffi::FN_BUILTIN)),
        );
        method(
            "ref",
            perry_ffi::fn_info!(#[realm("node:net.Server.prototype.ref")] reference export crate::payload_prototype::server_reference, 0; with_length(0), with_flags(perry_ffi::FN_BUILTIN)),
        );
        method(
            "unref",
            perry_ffi::fn_info!(#[realm("node:net.Server.prototype.unref")] reference export crate::payload_prototype::server_unreference, 0; with_length(0), with_flags(perry_ffi::FN_BUILTIN)),
        );
        js_server_install_async_dispose(object, false);
    }
}
