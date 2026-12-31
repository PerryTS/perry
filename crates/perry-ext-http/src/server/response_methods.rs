//! Response methods installed as their own bodies on the sealed HTTP prototypes.
//! The receiver word proves the response layout; the attached payload proves
//! the native owner. Other receivers keep the ordinary method dispatch.
use super::handle_dispatch::*;
use super::http2_server::compat_response::closed_response;
use super::response::checked_chunk;
use super::types::TAG_UNDEFINED;
use perry_ffi::TransientRootScope;
use perry_ffi::{JsFunctionInfo, JsThis, RawClosureHeader};

unsafe extern "C" {
    fn js_node_http_response_layout_receiver(receiver: f64) -> i32;
    fn js_node_http_method_fallback(
        c: *const RawClosureHeader,
        this: JsThis,
        a: f64,
        b: f64,
        d: f64,
    ) -> f64;
}

macro_rules! method {
    ($body:ident, $op:ident, $min:expr_2021, $server_only:expr_2021) => {
        extern "C" fn $body(
            c: *const RawClosureHeader,
            this: JsThis,
            a: f64,
            b: f64,
            d: f64,
        ) -> f64 {
            unsafe {
                let args = [a, b, d];
                let len = args
                    .iter()
                    .rposition(|v| v.to_bits() != TAG_UNDEFINED)
                    .map_or(0, |i| i + 1);
                let handle = (this.as_f64().to_bits() & super::types::PTR_MASK) as i64;
                if len.checked_sub($min).is_none()
                    || js_node_http_response_layout_receiver(this.as_f64()) == 0
                {
                    return js_node_http_method_fallback(c, this, a, b, d);
                }
                // Only native responses can be standalone OutgoingMessages.
                if !super::response_lean::is_lean(handle)
                    && (!super::response_payload::has_native_response(handle)
                        || ($server_only
                            && super::response::response_state(handle)
                                .is_some_and(|s| s.outgoing_message_only)))
                {
                    return js_node_http_method_fallback(c, this, a, b, d);
                }
                $op(handle, &args[..len])
            }
        }
    };
}
method!(set_header_body, set_header, 1, false);
#[rustfmt::skip] perry_ffi::realm_decl! { info perry_ffi::fn_info!(export static SET_HEADER = crate::server::response_methods::set_header_body, 3; with_declared(3)); realm { "node:http.OutgoingMessage.prototype.setHeader", capture = property_key, constructible = true, spec = {length = 2}, emit = metadata(realm_http_set_header_public); } }
method!(write_head_body, write_head, 1, true);
#[rustfmt::skip] perry_ffi::realm_decl! { info perry_ffi::fn_info!(export static WRITE_HEAD = crate::server::response_methods::write_head_body, 3; with_declared(3)); realm { "node:http.ServerResponse.prototype.writeHead", capture = property_key, constructible = true; } }
method!(write_body, write, 1, false);
#[rustfmt::skip] perry_ffi::realm_decl! { info perry_ffi::fn_info!(export static WRITE = crate::server::response_methods::write_body, 3; with_declared(3)); realm { "node:http.OutgoingMessage.prototype.write", capture = property_key, constructible = true; } }
method!(end_body, end, 0, false);
#[rustfmt::skip] perry_ffi::realm_decl! { info perry_ffi::fn_info!(export static END = crate::server::response_methods::end_body, 3; with_declared(3)); realm { "node:http.OutgoingMessage.prototype.end", capture = property_key, constructible = true; } }

// The header family, each its own body as node has them on
// `OutgoingMessage.prototype`: a call never names the method again.
method!(get_header_body, get_header, 1, false);
#[rustfmt::skip] perry_ffi::realm_decl! { info perry_ffi::fn_info!(export static GET_HEADER = crate::server::response_methods::get_header_body, 3; with_declared(3)); realm { "node:http.OutgoingMessage.prototype.getHeader", capture = property_key, constructible = true, spec = {length = 1}, emit = metadata(realm_http_get_header_public); } }
method!(has_header_body, has_header, 1, false);
#[rustfmt::skip] perry_ffi::realm_decl! { info perry_ffi::fn_info!(export static HAS_HEADER = crate::server::response_methods::has_header_body, 3; with_declared(3)); realm { "node:http.OutgoingMessage.prototype.hasHeader", capture = property_key, constructible = true, spec = {length = 1}, emit = metadata(realm_http_has_header_public); } }
method!(remove_header_body, remove_header, 1, false);
#[rustfmt::skip] perry_ffi::realm_decl! { info perry_ffi::fn_info!(export static REMOVE_HEADER = crate::server::response_methods::remove_header_body, 3; with_declared(3)); realm { "node:http.OutgoingMessage.prototype.removeHeader", capture = property_key, constructible = true, spec = {length = 1}, emit = metadata(realm_http_remove_header_public); } }
method!(append_header_body, append_header, 1, false);
#[rustfmt::skip] perry_ffi::realm_decl! { info perry_ffi::fn_info!(export static APPEND_HEADER = crate::server::response_methods::append_header_body, 3; with_declared(3)); realm { "node:http.OutgoingMessage.prototype.appendHeader", capture = property_key, constructible = true, spec = {length = 2}, emit = metadata(realm_http_append_header_public); } }
method!(get_headers_body, get_headers, 0, false);
#[rustfmt::skip] perry_ffi::realm_decl! { info perry_ffi::fn_info!(export static GET_HEADERS = crate::server::response_methods::get_headers_body, 3; with_declared(3)); realm { "node:http.OutgoingMessage.prototype.getHeaders", capture = property_key, constructible = true, spec = {length = 0}, emit = metadata(realm_http_get_headers_public); } }
method!(get_header_names_body, get_header_names, 0, false);
#[rustfmt::skip] perry_ffi::realm_decl! { info perry_ffi::fn_info!(export static GET_HEADER_NAMES = crate::server::response_methods::get_header_names_body, 3; with_declared(3)); realm { "node:http.OutgoingMessage.prototype.getHeaderNames", capture = property_key, constructible = true, spec = {length = 0}, emit = metadata(realm_http_get_header_names_public); } }
method!(set_headers_body, set_headers, 1, false);
#[rustfmt::skip] perry_ffi::realm_decl! { info perry_ffi::fn_info!(export static SET_HEADERS = crate::server::response_methods::set_headers_body, 3; with_declared(3)); realm { "node:http.OutgoingMessage.prototype.setHeaders", capture = property_key, constructible = true, spec = {length = 1}, emit = metadata(realm_http_set_headers_public); } }
method!(flush_headers_body, flush_headers, 0, false);
#[rustfmt::skip] perry_ffi::realm_decl! { info perry_ffi::fn_info!(export static FLUSH_HEADERS = crate::server::response_methods::flush_headers_body, 3; with_declared(3)); realm { "node:http.OutgoingMessage.prototype.flushHeaders", capture = property_key, constructible = true, spec = {length = 0}, emit = metadata(realm_http_flush_headers_public); } }

/// Whether `value` is the intrinsic `ServerResponse.prototype.writeHead` body
/// (a closure whose info is [`WRITE_HEAD`]), not a program's replacement.
pub(super) unsafe fn is_intrinsic_write_head(value: f64) -> bool {
    unsafe {
        if super::types::js_value_is_closure(value.to_bits() as i64) == 0 {
            return false;
        }
        let closure = (value.to_bits() & super::types::PTR_MASK) as *const perry_ffi::ClosureHeader;
        std::ptr::eq((*closure).info, &WRITE_HEAD)
    }
}

/// Cold prototype construction protocol of the existing HTTP export provider.
/// The result is immutable image metadata, never a JS value or a heap edge.
/// node's `IncomingMessage.prototype._addHeaderLine(field, value, dest)`, its
/// own body: `matchKnownFields` on `dest`, whatever the receiver.
extern "C" fn add_header_line_body(
    _c: *const RawClosureHeader,
    _this: JsThis,
    field: f64,
    value: f64,
    dest: f64,
) -> f64 {
    unsafe { super::request::js_node_http_im_add_header_line(0, field, value, dest) };
    f64::from_bits(TAG_UNDEFINED)
}
#[rustfmt::skip] perry_ffi::realm_decl! { info perry_ffi::fn_info!(export static ADD_HEADER_LINE = crate::server::response_methods::add_header_line_body, 3; with_declared(3)); realm { "node:http.IncomingMessage.prototype._addHeaderLine", capture = property_key, constructible = true, effects = { stores(arg(1) | prim(str) | fresh(Array.prototype, elems = [arg(1)]) -> strkey(arg(2))); stores(arg(1) -> elems(strkey(arg(2)))); returns(prim(undefined)) }; } }

pub(super) fn info(name: &str) -> f64 {
    let info = match name {
        "_addHeaderLine" => &ADD_HEADER_LINE,
        "setHeader" => &SET_HEADER,
        "writeHead" => &WRITE_HEAD,
        "write" => &WRITE,
        "end" => &END,
        "getHeader" => &GET_HEADER,
        "hasHeader" => &HAS_HEADER,
        "removeHeader" => &REMOVE_HEADER,
        "appendHeader" => &APPEND_HEADER,
        "getHeaders" => &GET_HEADERS,
        "getHeaderNames" => &GET_HEADER_NAMES,
        "setHeaders" => &SET_HEADERS,
        "flushHeaders" => &FLUSH_HEADERS,
        _ => return f64::from_bits(TAG_UNDEFINED),
    };
    f64::from_bits(info as *const JsFunctionInfo as u64)
}

pub(super) unsafe fn set_header(handle: i64, args: &[f64]) -> f64 {
    unsafe {
        let response_scope = TransientRootScope::enter();
        let response_root = response_scope.root_addr(handle);

        let value = response_scope.root_nanbox(
            args.get(1)
                .copied()
                .unwrap_or(f64::from_bits(TAG_UNDEFINED)),
        );
        if let Some(response) = super::response_lean::set_header(handle, args[0], value.get()) {
            return handle_to_pointer_f64(response);
        }
        let name = string_value_arg(args[0]);
        if !name.is_null() {
            // Pass the raw JSValue so array values (Set-Cookie) keep their
            // per-element structure for one-line-per-element wire output.
            super::response::js_node_http_res_set_header(response_root.get(), name, value.get());
        }
        handle_to_pointer_f64(response_root.get())
    }
}

/// The header name argument as the string the header store reads; `None`
/// for a non-string name, which every header method answers as a no-op.
unsafe fn header_name(name: f64) -> Option<*const perry_ffi::StringHeader> {
    let name = string_value_arg(name);
    (!name.is_null()).then_some(name)
}

pub(super) unsafe fn get_header(handle: i64, args: &[f64]) -> f64 {
    unsafe {
        match header_name(args[0]) {
            Some(name) => super::response::js_node_http_res_get_header(handle, name),
            None => f64::from_bits(TAG_UNDEFINED),
        }
    }
}

pub(super) unsafe fn has_header(handle: i64, args: &[f64]) -> f64 {
    unsafe {
        bool_value(
            header_name(args[0]).is_some_and(|name| {
                super::response::js_node_http_res_has_header(handle, name) != 0
            }),
        )
    }
}

pub(super) unsafe fn remove_header(handle: i64, args: &[f64]) -> f64 {
    unsafe {
        if let Some(name) = header_name(args[0]) {
            super::response::js_node_http_res_remove_header(handle, name);
        }
        f64::from_bits(TAG_UNDEFINED)
    }
}

pub(super) unsafe fn append_header(handle: i64, args: &[f64]) -> f64 {
    unsafe {
        let response_scope = TransientRootScope::enter();
        let response_root = response_scope.root_addr(handle);
        let value = response_scope.root_nanbox(
            args.get(1)
                .copied()
                .unwrap_or(f64::from_bits(TAG_UNDEFINED)),
        );
        if let Some(name) = header_name(args[0]) {
            super::response::js_node_http_res_append_header(response_root.get(), name, value.get());
        }
        handle_to_pointer_f64(response_root.get())
    }
}

pub(super) unsafe fn get_headers(handle: i64, _args: &[f64]) -> f64 {
    super::response::js_node_http_res_get_headers(handle)
}

pub(super) unsafe fn get_header_names(handle: i64, _args: &[f64]) -> f64 {
    super::response::js_node_http_res_get_header_names(handle)
}

pub(super) unsafe fn set_headers(handle: i64, args: &[f64]) -> f64 {
    let response_scope = TransientRootScope::enter();
    let response_root = response_scope.root_addr(handle);
    let headers = args.first().copied();
    super::response::js_node_http_res_set_headers(
        response_root.get(),
        headers.unwrap_or(f64::from_bits(TAG_UNDEFINED)),
    );
    handle_to_pointer_f64(response_root.get())
}

pub(super) unsafe fn flush_headers(handle: i64, args: &[f64]) -> f64 {
    if let Some(answer) = closed_response(handle, "flushHeaders", args) {
        return answer;
    }
    super::response::js_node_http_res_flush_headers(handle);
    f64::from_bits(TAG_UNDEFINED)
}

pub(crate) unsafe fn write_head(handle: i64, args: &[f64]) -> f64 {
    unsafe {
        if let Some(answer) = closed_response(handle, "writeHead", args) {
            return answer;
        }
        // Both paths return the live receiver after any allocating header work.
        let response = super::response::js_node_http_res_write_head(
            handle,
            number_arg(Some(args[0]), 200.0),
            raw_arg(args.get(1).copied()),
            raw_arg(args.get(2).copied()),
        );
        handle_to_pointer_f64(response)
    }
}

pub(super) unsafe fn write(handle: i64, args: &[f64]) -> f64 {
    let response_scope = TransientRootScope::enter();
    let response_root = response_scope.root_addr(handle);

    // `write(chunk[, encoding][, callback])` — the callback is the
    // last closure-valued arg (#4904).
    let cb = args
        .get(1..)
        .unwrap_or(&[])
        .iter()
        .rev()
        .map(|a| closure_arg(Some(*a)))
        .find(|c| *c != 0)
        .unwrap_or(0);
    let cb = response_scope.root_addr(cb);
    if let Some(answer) = closed_response(handle, "write", args) {
        return answer;
    }
    let undef = f64::from_bits(TAG_UNDEFINED);
    let encoding = args.get(1).copied().unwrap_or(undef);
    let chunk = args.first().copied().unwrap_or(undef);
    let chunk = checked_chunk(response_root.get(), chunk, encoding, false);
    if let Some(encoding) = args.get(1) {
        crate::server::response_cork::throw_unknown_chunked_encoding(
            response_root.get(),
            chunk,
            encoding.to_bits() as i64,
        );
    }
    let below_hwm = crate::server::response::js_node_http_res_write_with_cb(
        response_root.get(),
        chunk,
        cb.get(),
    ) != 0;
    crate::server::response::queue_compat_callbacks(response_root.get());
    bool_value(below_hwm)
}

pub(crate) unsafe fn end(handle: i64, args: &[f64]) -> f64 {
    unsafe {
        let response_scope = TransientRootScope::enter();
        let response_root = response_scope.root_addr(handle);
        let undef = f64::from_bits(TAG_UNDEFINED);

        // `end([chunk][, encoding][, callback])` — `end(cb)` passes the
        // callback first (#4904).
        let first = args.first().copied().unwrap_or(undef);
        let first_cb = closure_arg(Some(first));
        let (chunk, cb) = if first_cb != 0 {
            (undef, first_cb)
        } else {
            let cb = args
                .get(1..)
                .unwrap_or(&[])
                .iter()
                .rev()
                .map(|a| closure_arg(Some(*a)))
                .find(|c| *c != 0)
                .unwrap_or(0);
            (first, cb)
        };
        let cb = response_scope.root_addr(cb);
        if let Some(answer) = closed_response(handle, "end", args) {
            return answer;
        }
        let encoding = args.get(1).copied().unwrap_or(undef);
        if crate::server::response_lean::end(response_root.get(), chunk, encoding, cb.get()) {
            return handle_to_pointer_f64(response_root.get());
        }
        let chunk = checked_chunk(response_root.get(), chunk, encoding, true);
        crate::server::response_end::js_node_http_res_end_with_cb(
            response_root.get(),
            chunk,
            cb.get(),
        );
        handle_to_pointer_f64(response_root.get())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use perry_runtime::{gc, object, value};

    unsafe fn get(receiver: f64, name: &str) -> f64 {
        let key = perry_runtime::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
        let key = value::js_nanbox_string(key as i64);
        perry_runtime::proxy::js_reflect_get(receiver, key, receiver)
    }

    #[test]
    fn response_method_bodies_are_installed_and_legacy_handles_fall_back() {
        // HTTP prototype identity is per agent. A fresh agent exercises cold
        // construction even when another test already materialized a prototype.
        std::thread::Builder::new()
            .stack_size(16 << 20)
            .spawn(|| unsafe {
                crate::test_runtime::initialize();
                let scope = gc::RuntimeHandleScope::new();
                let response = scope.root_nanbox_f64(value::js_nanbox_pointer(
                    super::super::response::js_node_http_server_response_standalone_new(
                        f64::from_bits(TAG_UNDEFINED),
                    ),
                ));
                let receiver = || response.get_nanbox_f64();
                assert_eq!(
                    js_node_http_response_layout_receiver(receiver()),
                    1,
                    "the direct proof must be live"
                );
                for (name, info) in [
                    ("setHeader", &SET_HEADER),
                    ("writeHead", &WRITE_HEAD),
                    ("write", &WRITE),
                    ("end", &END),
                    ("getHeader", &GET_HEADER),
                    ("hasHeader", &HAS_HEADER),
                    ("removeHeader", &REMOVE_HEADER),
                    ("appendHeader", &APPEND_HEADER),
                    ("getHeaders", &GET_HEADERS),
                    ("getHeaderNames", &GET_HEADER_NAMES),
                    ("setHeaders", &SET_HEADERS),
                    ("flushHeaders", &FLUSH_HEADERS),
                ] {
                    let method = get(receiver(), name);
                    let c = (method.to_bits() & super::super::types::PTR_MASK)
                        as *const perry_runtime::closure::ClosureHeader;
                    assert_eq!(
                        (*c).info as usize,
                        info as *const JsFunctionInfo as usize,
                        "{name} must enter its own body"
                    );
                }
                let method = scope.root_nanbox_f64(get(receiver(), "setHeader"));
                let key = scope.root_nanbox_f64(value::js_nanbox_string(
                    perry_runtime::string::js_string_from_bytes(b"x-direct".as_ptr(), 8) as i64,
                ));
                let call = || {
                    perry_ffi::call_value(
                        method.get_nanbox_f64(),
                        JsThis::from_f64(receiver()),
                        &[key.get_nanbox_f64(), 42.0],
                    )
                };
                assert_eq!(call().to_bits(), receiver().to_bits());
                let handle = || (receiver().to_bits() & super::super::types::PTR_MASK) as i64;
                assert_eq!(
                    super::super::response::js_node_http_res_get_header(handle(), perry_ffi::string_arg_ptr(key.get_nanbox_f64())),
                    42.0
                );
                let field = perry_runtime::string::js_string_from_bytes(b"extra".as_ptr(), 5);
                object::js_object_set_field_by_name(
                    (receiver().to_bits() & super::super::types::PTR_MASK)
                        as *mut object::ObjectHeader,
                    field,
                    1.0,
                );
                assert_eq!(js_node_http_response_layout_receiver(receiver()), 1,
                "own-key growth preserves the ordinary response carrier; property lookup chooses the method");
                assert_eq!(call().to_bits(), receiver().to_bits());
                let other = scope.root_nanbox_f64(value::js_nanbox_pointer(
                    object::js_object_alloc(0, 0) as i64,
                ));
                let mut state = super::super::response::ResponseState::new();
                state.standalone = true;
                assert!(super::super::response_payload::attach_to(
                    other.get_nanbox_f64(),
                    state,
                    f64::from_bits(TAG_UNDEFINED)
                ));
                assert_eq!(
                    js_node_http_response_layout_receiver(other.get_nanbox_f64()),
                    1,
                    "the current ordinary layout and payload type prove an attached carrier"
                );
                let attached_result = perry_ffi::call_value(
                    method.get_nanbox_f64(),
                    JsThis::from_f64(other.get_nanbox_f64()),
                    &[key.get_nanbox_f64(), 43.0],
                );
                assert_eq!(attached_result.to_bits(), other.get_nanbox_f64().to_bits());
                let other_handle =
                    (other.get_nanbox_f64().to_bits() & super::super::types::PTR_MASK) as i64;
                assert_eq!(
                    super::super::response::js_node_http_res_get_header(other_handle, perry_ffi::string_arg_ptr(key.get_nanbox_f64())),
                    43.0
                );
                let legacy = perry_ffi::register_handle(
                    super::super::response::ServerResponse::new(),
                );
                let legacy_value = value::js_nanbox_pointer(legacy);
                assert_eq!(
                    js_node_http_response_layout_receiver(legacy_value), 0,
                    "a legacy handle has no ordinary layout word",
                );
                let legacy_result = perry_ffi::call_value(
                    method.get_nanbox_f64(), JsThis::from_f64(legacy_value),
                    &[key.get_nanbox_f64(), 44.0],
                );
                assert_eq!(
                    legacy_result.to_bits(), legacy_value.to_bits(),
                    "the complete fallback must remain live",
                );
                assert_eq!(
                    super::super::response::js_node_http_res_get_header(legacy, perry_ffi::string_arg_ptr(key.get_nanbox_f64())),
                    44.0,
                );
                perry_ffi::take_handle::<super::super::response::ServerResponse>(legacy);
            })
            .unwrap()
            .join()
            .unwrap();
    }
}
