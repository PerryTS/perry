//! Browser module objects owned and traced by the actual host module record.
//! Only an immutable provider code address is retained here; no managed roots.
use crate::{gc::RuntimeHandleScope, value::JSValue};
use std::{
    ffi::c_void,
    sync::atomic::{AtomicPtr, Ordering},
};

#[repr(C)]
pub struct NativeModuleCompletion {
    pub status: u32,
    pub reserved: u32,
    pub bits: u64,
}
type ImportMetaProvider = extern "C" fn(*const c_void) -> NativeModuleCompletion;
static IMPORT_META: AtomicPtr<()> = AtomicPtr::new(std::ptr::null_mut());

fn completion(call: impl FnOnce() -> f64) -> NativeModuleCompletion {
    let (status, value) = match crate::exception::js_call_catching(call) {
        Ok(value) => (0, value),
        Err(value) => (1, value),
    };
    NativeModuleCompletion {
        status,
        reserved: 0,
        bits: value.to_bits(),
    }
}

/// The provider must have process lifetime and resolve only admitted lexical
/// module tokens in the entered browser realm. Installation is immutable.
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_import_meta_install_v1(provider: ImportMetaProvider) -> bool {
    let pointer = provider as *mut ();
    IMPORT_META
        .compare_exchange(
            std::ptr::null_mut(),
            pointer,
            Ordering::AcqRel,
            Ordering::Acquire,
        )
        .is_ok()
        || IMPORT_META.load(Ordering::Acquire) == pointer
}

/// Compiler-only endpoint: token is this compiled module's immutable relocation,
/// never a URL or diagnostic name. A host throw is raised after its frame exits.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn js_native_import_meta(token: *const c_void) -> f64 {
    let pointer = IMPORT_META.load(Ordering::Acquire);
    if pointer.is_null() || token.is_null() {
        crate::object::object_ops::throw_object_type_error(
            b"Browser import.meta requires an admitted compiled module",
        );
    }
    let provider: ImportMetaProvider = unsafe { std::mem::transmute(pointer) };
    let scope = RuntimeHandleScope::new();
    let result = provider(token);
    assert_eq!(result.reserved, 0);
    let value = scope.root_nanbox_u64(result.bits);
    match result.status {
        0 => value.get_nanbox_f64(),
        1 => crate::exception::throw_open(value.get_nanbox_f64()),
        _ => panic!("Invalid browser import.meta completion"),
    }
}

fn define_data(
    object: f64,
    key: f64,
    value: f64,
    writable: bool,
    enumerable: bool,
    configurable: bool,
) {
    let scope = RuntimeHandleScope::new();
    let object = scope.root_nanbox_f64(object);
    let key = scope.root_nanbox_f64(key);
    let descriptor = unsafe {
        crate::object::descriptors::build_data_descriptor(value, writable, enumerable, configurable)
    };
    let descriptor = scope.root_nanbox_f64(descriptor);
    let result = crate::proxy::js_reflect_define_property(
        object.get_nanbox_f64(),
        key.get_nanbox_f64(),
        descriptor.get_nanbox_f64(),
    );
    assert_eq!(result.to_bits(), JSValue::bool(true).bits());
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_host_module_meta_new_v1(url: u64, resolve: u64) -> NativeModuleCompletion {
    completion(|| {
        let scope = RuntimeHandleScope::new();
        let url = scope.root_nanbox_u64(url);
        let resolve = scope.root_nanbox_u64(resolve);
        let object = crate::object::js_object_alloc_null_proto(0, 0);
        let object = scope.root_nanbox_u64(JSValue::pointer(object.cast::<u8>()).bits());
        for (name, value) in [(b"url".as_slice(), &url), (b"resolve".as_slice(), &resolve)] {
            let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
            let key = scope.root_nanbox_u64(JSValue::string_ptr(key).bits());
            define_data(
                object.get_nanbox_f64(),
                key.get_nanbox_f64(),
                value.get_nanbox_f64(),
                true,
                true,
                true,
            );
        }
        object.get_nanbox_f64()
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_host_empty_module_namespace_new_v1() -> NativeModuleCompletion {
    completion(|| {
        let scope = RuntimeHandleScope::new();
        let object = crate::object::js_object_alloc_null_proto(0, 0);
        let object = scope.root_nanbox_u64(JSValue::pointer(object.cast::<u8>()).bits());
        let text = crate::string::js_string_from_bytes(b"Module".as_ptr(), 6);
        let text = scope.root_nanbox_u64(JSValue::string_ptr(text).bits());
        let symbol = crate::symbol::well_known_symbol("toStringTag");
        let symbol = scope.root_nanbox_u64(JSValue::pointer(symbol.cast::<u8>()).bits());
        define_data(
            object.get_nanbox_f64(),
            symbol.get_nanbox_f64(),
            text.get_nanbox_f64(),
            false,
            false,
            false,
        );
        crate::object::js_finalize_namespace(object.get_nanbox_f64())
    })
}
