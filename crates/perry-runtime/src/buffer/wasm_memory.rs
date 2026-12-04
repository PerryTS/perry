use super::external::{span_length, Release};
use super::{backing::Backing, BufferHeader};
use crate::{gc::RuntimeHandleScope, native_handle::NativeHandleHeader, object::owned_state_bag};
use std::ffi::c_void;

/// The engine accounts for the bytes. The buffer retains the resource and
/// releases its storage lease through the ordinary pin and detach paths.
pub(crate) unsafe fn wasm_memory_buffer(
    data: *mut u8,
    length: u64,
    opaque: *mut c_void,
    release: Release,
    cell: *mut NativeHandleHeader,
) -> *mut BufferHeader {
    let Some(length) = span_length(data, length) else {
        return std::ptr::null_mut();
    };
    let scope = RuntimeHandleScope::new();
    let cell = scope.root_raw_mut_ptr(cell);
    let backing = Backing::external(data, length, opaque, release).with_external_accounting();
    let buffer = scope.root_raw_mut_ptr(super::header::alloc_backing(
        crate::gc::GC_TYPE_BUFFER_ARRAY_BUFFER,
        backing,
        length,
    ));
    let properties =
        buffer.with_mut_ptr::<BufferHeader, _>(|buffer| super::store::bag_ensure(buffer as usize));
    let owner = cell
        .with_mut_ptr::<NativeHandleHeader, _>(|cell| crate::value::js_nanbox_pointer(cell as i64));
    owned_state_bag::store(
        properties as usize,
        owned_state_bag::NATIVE_WASM_BUFFER_OWNER,
        owner,
    );
    let key = "WebAssembly.Memory".encode_utf16().collect();
    buffer.with_mut_ptr(|buffer: *mut BufferHeader| {
        assert!(super::header::native_set_detach_key(buffer as usize, key));
        buffer
    })
}

pub(crate) unsafe fn wasm_memory_buffer_detach(address: usize) {
    let scope = RuntimeHandleScope::new();
    let buffer = scope.root_raw_mut_ptr(address as *mut BufferHeader);
    let properties = super::store::bag(address);
    if !properties.is_null() {
        owned_state_bag::store(
            properties as usize,
            owned_state_bag::NATIVE_WASM_BUFFER_OWNER,
            f64::from_bits(crate::value::TAG_UNDEFINED),
        );
    }
    buffer.with_mut_ptr::<BufferHeader, _>(|buffer| {
        super::detach::detach_array_buffer(buffer as usize)
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn detach_releases_one_lease_and_only_its_private_owner_edge() {
        static RELEASES: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C" fn release(_: *mut c_void) {
            RELEASES.fetch_add(1, Ordering::Relaxed);
        }

        let scope = RuntimeHandleScope::new();
        let handle = scope.root_nanbox_f64(crate::native_handle::js_native_handle_new_borrowed(
            1,
            1,
            0,
            0,
            b"lease".as_ptr(),
            5,
        ));
        let cell = crate::JSValue::from_bits(handle.get_nanbox_u64())
            .as_pointer::<NativeHandleHeader>()
            .cast_mut();
        let mut bytes = 0u64;
        unsafe {
            let buffer = scope.root_raw_mut_ptr(wasm_memory_buffer(
                (&raw mut bytes).cast(),
                8,
                std::ptr::null_mut(),
                release,
                cell,
            ));
            let address = buffer.get_raw_mut_ptr::<BufferHeader>() as usize;
            let properties = scope.root_raw_mut_ptr(super::super::store::bag(address));
            let properties = || properties.get_raw_mut_ptr::<crate::ObjectHeader>() as usize;
            assert_eq!(
                owned_state_bag::load(properties(), owned_state_bag::NATIVE_WASM_BUFFER_OWNER)
                    .to_bits(),
                handle.get_nanbox_u64()
            );
            owned_state_bag::store(properties(), owned_state_bag::ASYNC_RESOURCE, 7.0);
            let before = crate::gc::test_external_side_live_bytes();
            wasm_memory_buffer_detach(address);
            assert_eq!(crate::gc::test_external_side_live_bytes(), before);
            assert_eq!(
                owned_state_bag::load(properties(), owned_state_bag::NATIVE_WASM_BUFFER_OWNER)
                    .to_bits(),
                crate::value::TAG_UNDEFINED
            );
            assert_eq!(
                owned_state_bag::load(properties(), owned_state_bag::ASYNC_RESOURCE),
                7.0
            );
            assert!(super::super::is_detached_buffer(address));
            wasm_memory_buffer_detach(address);
            assert_eq!(RELEASES.load(Ordering::Relaxed), 1);
        }
    }
}
