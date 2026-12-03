//! Genuine Module reflection. Descriptor objects and copied section buffers are
//! allocated in the entered builtin method realm, with no authored setters.
use super::{bridge, common::*, ffi, surface};
use crate::{gc::RuntimeHandleScope, object::global_this::host_language_intrinsics as language};
use std::ffi::c_char;

fn kind_name(kind: u8) -> &'static str {
    use perry_abi::wasm_host::*;
    match kind {
        WASM_EXTERN_KIND_FUNCTION => "function",
        WASM_EXTERN_KIND_TABLE => "table",
        WASM_EXTERN_KIND_MEMORY => "memory",
        WASM_EXTERN_KIND_GLOBAL => "global",
        _ => unreachable!("validated engine external kind"),
    }
}

unsafe fn copy_bytes(data: *const u8, len: usize) -> Vec<u8> {
    if len == 0 {
        return Vec::new();
    }
    assert!(!data.is_null(), "engine metadata span");
    std::slice::from_raw_parts(data, len).to_vec()
}

/// All bytes are valid Wasm UTF-8, including embedded NUL. They never pass
/// through CStr or a lossy string conversion.
fn descriptor(fields: &[(&'static str, &[u8])]) -> f64 {
    let scope = RuntimeHandleScope::new();
    let object = scope.root_nanbox_f64(boxed(crate::object::js_object_alloc(0, 0)));
    for (key, bytes) in fields {
        let value = scope.root_string_ptr(crate::string::js_string_from_bytes(
            bytes.as_ptr(),
            u32::try_from(bytes.len()).expect("validated Wasm name length"),
        ));
        define(
            object.get_nanbox_f64(),
            key,
            value.with_const_ptr::<crate::StringHeader, _>(|value| {
                crate::value::js_nanbox_string(value as i64)
            }),
            true,
            true,
            true,
        );
    }
    object.get_nanbox_f64()
}

pub(super) unsafe fn run(id: u8, module: f64, name: f64) -> f64 {
    assert!(matches!(id, 10..=12), "Module metadata method ID");
    let scope = RuntimeHandleScope::new();
    let module = scope.root_nanbox_f64(module);
    let name = scope.root_nanbox_f64(name);
    // Branding precedes section-name coercion. GetModule never unwraps a Proxy
    // or accepts a lookalike/prototype-only wrapper.
    surface::cell(module.get_nanbox_f64(), surface::Family::Module);
    let section_name = if id == 12 {
        if crate::value::JSValue::from_bits(name.get_nanbox_u64()).is_undefined() {
            fail(b"WebAssembly.Module.customSections requires a section name");
        }
        let primitive =
            scope.root_nanbox_f64(language::to_primitive(name.get_nanbox_f64(), "string"));
        crate::builtins::reject_symbol_to_string(primitive.get_nanbox_f64());
        let string = scope.root_string_ptr(crate::builtins::js_string_coerce(
            primitive.get_nanbox_f64(),
        ));
        // Preserve WTF-8 exactly: an unpaired surrogate must not turn into a
        // replacement character that accidentally matches a valid Wasm name.
        string.with_string_bytes(|bytes| bytes.to_vec())
    } else {
        Vec::new()
    };
    let handle = bridge::handle(surface::cell(
        module.get_nanbox_f64(),
        surface::Family::Module,
    ));
    let count = match id {
        10 => ffi::perry_wasm_host_module_exports_len(handle),
        11 => ffi::perry_wasm_host_module_imports_len(handle),
        12 => ffi::perry_wasm_host_module_custom_sections_len(
            handle,
            section_name.as_ptr().cast(),
            section_name.len(),
        ),
        _ => unreachable!(),
    };
    let array = scope.root_raw_mut_ptr(crate::array::js_array_alloc_with_length(
        u32::try_from(count).expect("validated Wasm metadata count"),
    ));
    for index in 0..count {
        // Engine pointers are native, but the managed Module owner remains
        // rooted across every allocation so its native payload cannot retire.
        let value = match id {
            10 | 11 => {
                let mut module_name: *const c_char = std::ptr::null();
                let mut module_len = 0;
                let mut item_name: *const c_char = std::ptr::null();
                let mut item_len = 0;
                let mut kind = 0;
                let ok = if id == 10 {
                    ffi::perry_wasm_host_module_export_at(
                        handle,
                        index,
                        &mut item_name,
                        &mut item_len,
                        &mut kind,
                    )
                } else {
                    ffi::perry_wasm_host_module_import_at(
                        handle,
                        index,
                        &mut module_name,
                        &mut module_len,
                        &mut item_name,
                        &mut item_len,
                        &mut kind,
                    )
                };
                assert_eq!(ok, 1, "validated Module metadata index");
                let item = copy_bytes(item_name.cast(), item_len);
                let kind = kind_name(kind).as_bytes();
                if id == 10 {
                    descriptor(&[("name", &item), ("kind", kind)])
                } else {
                    let source = copy_bytes(module_name.cast(), module_len);
                    descriptor(&[("module", &source), ("name", &item), ("kind", kind)])
                }
            }
            12 => {
                let mut data = std::ptr::null();
                let mut len = 0;
                assert_eq!(
                    ffi::perry_wasm_host_module_custom_section_at(
                        handle,
                        section_name.as_ptr().cast(),
                        section_name.len(),
                        index,
                        &mut data,
                        &mut len,
                    ),
                    1,
                    "validated custom-section index"
                );
                // Each call and each repeated custom section gets independent
                // mutable ArrayBuffer storage; the immutable engine bytes stay
                // untouched by authored writes or detachments.
                let bytes = copy_bytes(data, len);
                crate::buffer::bytes::from_slice(crate::buffer::bytes::Brand::ArrayBuffer, &bytes)
            }
            _ => unreachable!(),
        };
        let value = scope.root_nanbox_f64(value);
        array.with_mut_ptr(|array| {
            crate::array::js_array_set_f64(array, index as u32, value.get_nanbox_f64())
        });
    }
    array.with_mut_ptr::<crate::array::ArrayHeader, _>(|array| boxed(array))
}
