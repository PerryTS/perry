//! The objects of `node:http2` that no export constructs: servers, sessions
//! and streams. perry-ext-http keeps their native state in a record of its
//! handle registry. The object is an ordinary one on Node's prototype chain,
//! and a private slot holds the handle, so that the collector finds the record
//! through it.
use super::native_module::constructor_shapes::native_constructor_value;
use super::native_module::minted_native_callable_export;
use super::runtime_layouts::{self as layouts, NP_SYMBOL_HTTP2_HANDLE};
use super::{ObjectHeader, shaped_symbols};
use crate::codegen_abi::LayoutWord;

/// By the number perry-ext-http gives a kind (`http2_server::object::Kind`).
/// Each is the key of its one value.
const CONSTRUCTORS: [&str; 6] = [
    "http2\0#Http2Server",
    "http2\0#Http2SecureServer",
    "http2\0#ServerHttp2Session",
    "http2\0#ClientHttp2Session",
    "http2\0#ServerHttp2Stream",
    "http2\0#ClientHttp2Stream",
];

/// The position of the handle's key, after those of the emitter.
const HANDLE_KEY: usize = layouts::EVENT_EMITTER::SLOT_COUNT;

/// An object of `prototype` with the slots of an emitter, which its initializer
/// fills.
fn birth(prototype: &crate::gc::RuntimeHandle<'_>) -> f64 {
    let address = crate::value::js_nanbox_get_pointer(prototype.get_nanbox_f64()) as usize;
    // SAFETY: a live prototype object, and a registered emitter layout.
    let object = unsafe {
        super::proto_validity::mark_object_as_prototype(address).and_then(|serial| {
            super::layout_desc::alloc_derived_layout_object(
                &*layouts::EVENT_EMITTER::desc(),
                serial,
                prototype,
                LayoutWord(0),
                1,
            )
        })
    };
    match object {
        Some(object) => crate::value::js_nanbox_pointer(object as i64),
        None => super::js_object_create(prototype.get_nanbox_f64()),
    }
}

/// A new object of `kind` for the record of `handle`, a boxed handle.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http2_object_create(kind: u32, handle: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let handle = scope.root_nanbox_f64(handle);
    let key = CONSTRUCTORS[kind as usize];
    let constructor = minted_native_callable_export(key)
        .unwrap_or_else(|| native_constructor_value("http2", &key["http2\0".len()..]));
    // Nobody can delete or replace the `prototype` of these classes.
    let constructor = crate::value::js_nanbox_get_pointer(constructor) as usize;
    let prototype = crate::closure::closure_get_dynamic_prop(constructor, "prototype");
    let prototype = scope.root_nanbox_f64(prototype);
    let object = scope.root_nanbox_f64(birth(&prototype));
    crate::node_stream::init_newborn_emitter(object.get_nanbox_f64());
    // SAFETY: a static atom, and a live object made above.
    unsafe {
        let symbol = layouts::runtime_symbol_of_atom(&NP_SYMBOL_HTTP2_HANDLE)
            .expect("the handle key is a runtime symbol") as usize;
        let object = crate::value::js_nanbox_get_pointer(object.get_nanbox_f64()) as usize;
        let entry = crate::native_payload::PAYLOAD_ENTRY;
        shaped_symbols::define(object, symbol, handle.get_nanbox_u64(), entry);
    }
    object.get_nanbox_f64()
}

/// The boxed handle behind an HTTP/2 object.
pub(crate) fn native_handle(value: f64) -> Option<f64> {
    let symbol = layouts::bound_runtime_symbol(&NP_SYMBOL_HTTP2_HANDLE)?;
    let object: *mut ObjectHeader = crate::native_payload::any_object(value)?;
    // SAFETY: `any_object` proved a live ordinary object.
    unsafe { shaped_symbols::own_private_at(object, symbol, HANDLE_KEY) }.map(f64::from_bits)
}

/// The boxed handle behind an HTTP/2 object or behind the first of its
/// prototypes that has one, `undefined` for another value.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http2_object_handle(value: f64) -> f64 {
    const MOST_PROTOTYPES: usize = 16;
    if let Some(handle) = native_handle(value) {
        return handle;
    }
    let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
    let scope = crate::gc::RuntimeHandleScope::new();
    let at = scope.root_nanbox_f64(value);
    for _ in 0..MOST_PROTOTYPES {
        // A handle has no prototype to ask, and a proxy would run its trap.
        if crate::native_payload::any_object(at.get_nanbox_f64()).is_none() {
            break;
        }
        at.set_nanbox_f64(super::js_object_get_prototype_of(at.get_nanbox_f64()));
        if let Some(handle) = native_handle(at.get_nanbox_f64()) {
            return handle;
        }
    }
    undefined
}

/// `net.Socket.prototype`, or `tls.TLSSocket.prototype`.
#[unsafe(no_mangle)]
pub extern "C" fn js_node_http2_socket_prototype(tls: bool) -> f64 {
    let (module, name) = match tls {
        true => ("tls", "TLSSocket"),
        false => ("net", "Socket"),
    };
    super::object_ops::native_export_prototype_value(module, name)
}
