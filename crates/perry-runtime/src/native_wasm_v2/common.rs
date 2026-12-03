//! Shared rooted observable operations. All calls use actual creation realms.
use crate::{gc::RuntimeHandleScope, value::JSValue};
pub(super) fn undefined() -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}
/// Private dense bags have no inherited entries. A missing slot represents
/// undefined even when an Array prototype has a property at the same index.
pub(super) unsafe fn private_slot(bag: *const crate::array::ArrayHeader, index: u32) -> f64 {
    if bag.is_null() || index >= (*bag).length || index >= (*bag).capacity {
        return undefined();
    }
    let bits = *crate::array::array_elements_ptr(bag).add(index as usize);
    if bits == crate::value::TAG_HOLE {
        undefined()
    } else {
        f64::from_bits(bits)
    }
}

pub(super) fn text(value: &str) -> f64 {
    crate::value::js_nanbox_string(crate::string::js_string_from_bytes(
        value.as_ptr(),
        value.len() as u32,
    ) as i64)
}
pub(super) fn boxed<T>(value: *const T) -> f64 {
    crate::value::js_nanbox_pointer(value as i64)
}
pub(super) fn fail(message: &[u8]) -> ! {
    crate::object::throw_object_type_error(message)
}
pub(super) fn get(target: f64, name: &str) -> f64 {
    let scope = RuntimeHandleScope::new();
    let target = scope.root_nanbox_f64(target);
    let key = scope.root_nanbox_f64(text(name));
    crate::proxy::js_reflect_get_with_explicit_receiver(
        target.get_nanbox_f64(),
        key.get_nanbox_f64(),
        target.get_nanbox_f64(),
    )
}
pub(super) fn invoke(function: f64, receiver: f64, args: &[f64]) -> f64 {
    let _boundary = crate::object::prototype_chain::UserCodeResolutionBoundary::enter();
    match crate::object::host_global::invoke_function(function, receiver, args) {
        Ok(v) => v,
        Err(e) => crate::exception::throw_open(e),
    }
}
pub(super) fn prototype(owner: f64, family: u32) -> f64 {
    crate::object::global_this::host_core_intrinsics::intrinsic_default_prototype(owner, family)
        .unwrap_or_else(|| fail(b"WebAssembly intrinsic lacks its live creation realm"))
}
pub(super) fn define(target: f64, name: &'static str, value: f64, w: bool, e: bool, c: bool) {
    crate::object::global_this::host_core_intrinsics::define_data(
        target.to_bits(),
        name,
        value.to_bits(),
        w,
        e,
        c,
    )
}
pub(super) fn error(owner: f64, kind: u32, message: &str) -> f64 {
    let scope = RuntimeHandleScope::new();
    let owner = scope.root_nanbox_f64(owner);
    let message = scope.root_nanbox_f64(text(message));
    let ctor = scope.root_nanbox_f64(prototype(owner.get_nanbox_f64(), 130 + kind));
    unsafe {
        crate::object::global_this::host_core_intrinsics::try_construct(
            ctor.get_nanbox_f64(),
            [message.get_nanbox_f64()].as_ptr(),
            1,
            ctor.get_nanbox_f64(),
        )
    }
    .expect("native Wasm error constructor")
}
pub(super) unsafe fn engine_error(owner: f64, kind: u32, message: *mut std::ffi::c_char) -> f64 {
    let value = if message.is_null() {
        "WebAssembly engine operation failed".to_owned()
    } else {
        std::ffi::CStr::from_ptr(message)
            .to_string_lossy()
            .into_owned()
    };
    if !message.is_null() {
        super::ffi::perry_wasm_host_string_free(message)
    }
    error(owner, kind, &value)
}
pub(super) fn native_bytes(value: f64) -> Vec<u8> {
    let scope = RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let copied = crate::buffer::bytes::no_gc(|token| {
        crate::buffer::bytes::bytes(value.get_nanbox_f64(), token).map(|bytes| bytes.to_vec())
    });
    copied.unwrap_or_else(|_| fail(b"WebAssembly requires a live BufferSource"))
}
/// Publish exact edge bags for the Store's current reference graph. O(1) when
/// the engine's reference epoch is unchanged and no new owner awaits its
/// first bag (see owner_index), which is the case for nearly every call.
pub(super) unsafe fn refresh() {
    let epoch = match super::ffi::perry_wasm_host_ref_epoch_v2() {
        0 => None,
        epoch => Some(epoch),
    };
    super::owner_index::refresh_all(epoch, |kind, handle| {
        if kind == super::owned_resource::Kind::Module {
            return Vec::new();
        }
        unsafe extern "C" fn visit(
            ctx: *mut std::ffi::c_void,
            words: *const super::custody::RootWord,
            len: usize,
        ) {
            if len != 0 {
                (*ctx.cast::<Vec<super::custody::RootWord>>())
                    .extend_from_slice(std::slice::from_raw_parts(words, len))
            }
        }
        let mut words = Vec::new();
        assert_eq!(
            super::ffi::perry_wasm_host_snapshot_v2(
                handle,
                if kind == super::owned_resource::Kind::Instance {
                    1
                } else {
                    2
                },
                (&mut words as *mut Vec<super::custody::RootWord>).cast(),
                visit
            ),
            1
        );
        words
    });
}
pub(super) fn boolean(value: bool) -> f64 {
    f64::from_bits(if value {
        crate::value::TAG_TRUE
    } else {
        crate::value::TAG_FALSE
    })
}
pub(super) fn address(value: u64, is64: bool) -> f64 {
    if is64 {
        f64::from_bits(
            JSValue::bigint_ptr(crate::bigint::js_bigint_from_i128_parts(value, 0)).bits(),
        )
    } else {
        value as f64
    }
}

pub(super) unsafe fn snapshot_words(
    handle: *mut std::ffi::c_void,
) -> Vec<super::custody::RootWord> {
    unsafe extern "C" fn visit(
        ctx: *mut std::ffi::c_void,
        words: *const super::custody::RootWord,
        len: usize,
    ) {
        if len != 0 {
            (*ctx.cast::<Vec<super::custody::RootWord>>())
                .extend_from_slice(std::slice::from_raw_parts(words, len))
        }
    }
    let mut words = Vec::new();
    assert_eq!(
        super::ffi::perry_wasm_host_snapshot_v2(
            handle,
            2,
            (&mut words as *mut Vec<super::custody::RootWord>).cast(),
            visit
        ),
        1
    );
    words
}

pub(super) fn range(message: &[u8]) -> ! {
    let text = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_open(boxed(crate::error::js_error_new_with_name_message(
        b"RangeError",
        text,
    )))
}
