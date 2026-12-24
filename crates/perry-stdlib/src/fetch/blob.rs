//! WebIDL operations shared by Blob and File. A saved method uses its call
//! receiver even after the prototype or the global constructor changes.
use super::*;
use perry_runtime::closure::{ClosureHeader, JsThis};

fn receiver(this: JsThis) -> f64 {
    let handle = perry_runtime::object::js_fetch_unwrap_handle(this.as_f64());
    if !BLOB_REGISTRY
        .lock()
        .unwrap()
        .contains_key(&handle_id(handle))
    {
        unsafe { throw_fetch_type_error("Illegal invocation") };
    }
    handle
}

extern "C" fn stream(_: *const ClosureHeader, this: JsThis) -> f64 {
    unsafe { js_blob_stream(receiver(this)) }
}

extern "C" fn slice(
    _: *const ClosureHeader,
    this: JsThis,
    start: f64,
    end: f64,
    content_type: f64,
) -> f64 {
    let handle = receiver(this);
    let _fetch_roots = lifecycle::pin_handles(&[handle]);
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let end = scope.root_nanbox_f64(end);
    let content_type = scope.root_nanbox_f64(content_type);
    let offset = |v: f64| {
        if v.to_bits() == TAG_UNDEFINED {
            f64::NAN
        } else {
            perry_runtime::builtins::js_number_coerce(v)
        }
    };
    let start = offset(start);
    let end = offset(end.get_nanbox_f64());
    let content_type = content_type.get_nanbox_f64();
    let type_ptr = if content_type.to_bits() == TAG_UNDEFINED {
        std::ptr::null()
    } else {
        perry_runtime::value::js_jsvalue_to_string(content_type) as *const StringHeader
    };
    unsafe { js_blob_slice(handle, start, end, type_ptr) }
}

extern "C" fn array_buffer(_: *const ClosureHeader, this: JsThis) -> f64 {
    let promise = unsafe { js_blob_array_buffer(receiver(this)) };
    perry_runtime::js_nanbox_pointer(promise as i64)
}

extern "C" fn bytes(_: *const ClosureHeader, this: JsThis) -> f64 {
    let promise = unsafe { js_blob_bytes(receiver(this)) };
    perry_runtime::js_nanbox_pointer(promise as i64)
}

/// `blob.textStream()`: the bytes of `blob.stream()` through a
/// `TextDecoderStream`.
extern "C" fn text_stream(_: *const ClosureHeader, this: JsThis) -> f64 {
    let undefined = f64::from_bits(TAG_UNDEFINED);
    unsafe {
        let bytes = js_blob_stream(receiver(this));
        let decoder = crate::streams::js_stream_web_text_decoder_stream_new(undefined, undefined);
        crate::streams::js_readable_stream_pipe_through_pair(bytes, decoder, undefined)
    }
}

extern "C" fn text(_: *const ClosureHeader, this: JsThis) -> f64 {
    let promise = unsafe { js_blob_text(receiver(this)) };
    perry_runtime::js_nanbox_pointer(promise as i64)
}

/// The operations, in node v26's own-key order; the runtime installs the
/// `type` and `size` getters before them.
pub(crate) fn install_prototype(proto: *mut perry_runtime::ObjectHeader) {
    headers::define(proto, "slice", perry_runtime::fn_info!(#[realm(Blob.prototype.slice, effects = { coerce(arg(0), ToPrimitive); coerce(arg(1), ToPrimitive); coerce(arg(2), ToPrimitive); stores(fresh); returns(fresh(Blob.prototype)) })] export crate::fetch::blob::slice, 3; with_declared(3), with_length(0)), 0);
    headers::define(proto, "arrayBuffer", perry_runtime::fn_info!(#[realm(Blob.prototype.arrayBuffer, effects = { stores(fresh); returns(promise(fresh(ArrayBuffer.prototype), reject = fresh(TypeError.prototype) | fresh(DOMException.prototype))) })] export crate::fetch::blob::array_buffer, 0; with_declared(0)), 0);
    headers::define(proto, "text", perry_runtime::fn_info!(#[realm(Blob.prototype.text, effects = { stores(fresh); returns(promise(prim(str), reject = fresh(TypeError.prototype) | fresh(DOMException.prototype))) })] export crate::fetch::blob::text, 0; with_declared(0)), 0);
    headers::define(proto, "bytes", perry_runtime::fn_info!(#[realm(Blob.prototype.bytes, effects = { stores(fresh); returns(promise(fresh(Uint8Array.prototype), reject = fresh(TypeError.prototype) | fresh(DOMException.prototype))) })] export crate::fetch::blob::bytes, 0; with_declared(0)), 0);
    headers::define(proto, "stream", perry_runtime::fn_info!(#[realm(Blob.prototype.stream, effects = { stores(fresh); returns(fresh(ReadableStream.prototype, slots = {queue: fresh(Uint8Array.prototype)})) })] export crate::fetch::blob::stream, 0; with_declared(0)), 0);
    headers::define(proto, "textStream", perry_runtime::fn_info!(#[realm(Blob.prototype.textStream, effects = { stores(fresh); returns(fresh(ReadableStream.prototype)) })] export crate::fetch::blob::text_stream, 0; with_declared(0)), 0);
}
