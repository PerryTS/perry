//! `exportKeyingMaterial()` of a socket with a `net.Socket`'s TLS connection.
//! In the runtime because the external net archive must also work in programs
//! that do not enable the stdlib's TLS module.

use crate::value::JSValue;

/// `(owner, length, label, label_len, context, context_len)`; a null `context`
/// is none. Returns a `Buffer`, or throws.
pub type ExportKeyingMaterial =
    unsafe extern "C" fn(f64, usize, *const u8, usize, *const u8, usize) -> f64;

static EXPORTER: std::sync::OnceLock<ExportKeyingMaterial> = std::sync::OnceLock::new();

/// The crate that made the handshake has the secrets.
#[unsafe(no_mangle)]
pub extern "C" fn js_tls_lend_exporter(export: ExportKeyingMaterial) {
    let _ = EXPORTER.set(export);
}

/// What a program asks for, checked as Node checks it.
pub struct Request {
    pub length: usize,
    pub label: Vec<u8>,
    pub context: Option<Vec<u8>>,
}

impl Request {
    /// Throws on an argument that Node refuses.
    pub fn read(length: f64, label: f64, context: f64) -> Self {
        let length =
            crate::validators::validate_integer(length, "length", 1.0, f64::from(u32::MAX));
        crate::validators::validate_string(label, "label");
        // Copied before the label, whose reading can allocate.
        let bytes = crate::buffer::bytes::no_gc(|scope| {
            let bytes = crate::buffer::bytes::bytes(context, scope).ok()?;
            Some(bytes.to_vec())
        });
        if bytes.is_none() && !JSValue::from_bits(context.to_bits()).is_undefined() {
            crate::validators::throw_invalid_arg_type(
                "context",
                "an instance of Buffer, TypedArray, or DataView",
                context,
            );
        }
        Self {
            length: length as usize,
            label: super::strict_string(label).unwrap_or_default().into_bytes(),
            context: bytes,
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_tls_client_export_keying_material(
    owner: i64,
    length: f64,
    label: f64,
    context: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let owner = scope.root_nanbox_f64(crate::object::handle_receiver_value(owner));
    let request = Request::read(length, label, context);
    let Some(export) = EXPORTER.get() else {
        crate::fs::validate::throw_error_with_code(
            "TLS socket connection must be securely established",
            "ERR_TLS_INVALID_STATE",
        );
    };
    let context = request.context.as_deref();
    let (context, context_len) =
        context.map_or((std::ptr::null(), 0), |it| (it.as_ptr(), it.len()));
    let label = &request.label;
    // SAFETY: the slices are live for the call.
    unsafe {
        export(
            owner.get_nanbox_f64(),
            request.length,
            label.as_ptr(),
            label.len(),
            context,
            context_len,
        )
    }
}

#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_TLS_LEND_EXPORTER: extern "C" fn(ExportKeyingMaterial) = js_tls_lend_exporter;
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_TLS_CLIENT_EXPORT_KEYING_MATERIAL: extern "C" fn(i64, f64, f64, f64) -> f64 =
    js_tls_client_export_keying_material;
