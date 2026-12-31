//! Common utilities for stdlib modules

use perry_runtime::{StringHeader, string::str_bytes_from_jsvalue, value::JSValue};

pub mod handle;
#[cfg(test)]
mod handle_lifecycle_tests;
pub(crate) mod thread_config;
// The promise bridge — the main-thread settle queue and pump, and the only
// async bridge perry-stdlib has.
// Gated on `async-bridge`; always-on code that references it must also be
// `#[cfg(feature = "async-bridge")]`-gated.
#[cfg(feature = "async-bridge")]
pub mod async_bridge;
pub mod dispatch;
pub(crate) mod dispatch_http;
pub mod feature_hooks;
pub mod net_method_values;
mod net_socket_bridge;
pub mod wrapper_imports;

#[cfg(feature = "async-bridge")]
pub use async_bridge::*;
pub use dispatch::*;
pub use handle::*;

/// Copy a runtime string header into an owned UTF-8 string.
///
/// Half a surrogate pair is U+FFFD. Other invalid UTF-8 and values from Perry's
/// native-handle address band are rejected. The owned return is intentional: callers may allocate or cross
/// an async boundary after this function returns, so no GC-managed payload
/// borrow may escape this accessor.
///
/// # Safety
///
/// `ptr` must be null, a native handle-band value, or point to a live Perry
/// [`StringHeader`].
#[cfg(any(
    feature = "bundled-events",
    feature = "container",
    feature = "crypto",
    feature = "database-sqlite",
    feature = "tls-runtime",
    feature = "web-fetch"
))]
pub(crate) unsafe fn string_from_header(ptr: *const StringHeader) -> Option<String> {
    use std::borrow::Cow;

    map_string_header_bytes(ptr, |bytes| {
        // SAFETY: `map_string_header_bytes` read these bytes behind `ptr`.
        let text = unsafe { perry_runtime::string::wire_payload(ptr, bytes) };
        match text {
            // SAFETY: as above.
            Cow::Borrowed(bytes) => {
                unsafe { perry_runtime::string::utf8_payload(ptr, bytes) }.map(str::to_owned)
            }
            Cow::Owned(bytes) => String::from_utf8(bytes).ok(),
        }
    })
    .flatten()
}

/// Copy a runtime string header into an owned string, replacing invalid UTF-8.
///
/// # Safety
///
/// `ptr` has the same requirements as [`string_from_header`].
pub(crate) unsafe fn string_from_header_lossy(ptr: *const StringHeader) -> Option<String> {
    map_string_header_bytes(ptr, perry_runtime::string::to_owned_utf8)
}

/// Run a synchronous operation on the unified string bytes. The callback must
/// not allocate through Perry, invoke JavaScript, or retain the borrowed bytes.
pub(crate) unsafe fn map_string_header_bytes<T>(
    ptr: *const StringHeader,
    map: impl FnOnce(&[u8]) -> T,
) -> Option<T> {
    if ptr.is_null() || perry_runtime::value::addr_class::is_handle_band(ptr as usize) {
        return None;
    }

    let value = f64::from_bits(JSValue::string_ptr(ptr as *mut StringHeader).bits());
    let mut scratch = [0; perry_runtime::value::SHORT_STRING_MAX_LEN];
    let (data, len) = str_bytes_from_jsvalue(value, &mut scratch)?;
    let bytes = std::slice::from_raw_parts(data, len as usize);
    Some(map(bytes))
}

#[cfg(test)]
mod string_header_tests {
    use super::*;

    #[test]
    fn string_readers_reject_null_and_handle_band_values() {
        for ptr in [
            std::ptr::null(),
            std::ptr::without_provenance::<StringHeader>(1),
            (perry_runtime::value::addr_class::HANDLE_BAND_MAX - 1) as *const StringHeader,
        ] {
            assert!(unsafe { string_from_header(ptr) }.is_none());
            assert!(unsafe { string_from_header_lossy(ptr) }.is_none());
            assert!(unsafe { map_string_header_bytes(ptr, <[u8]>::to_vec) }.is_none());
        }
    }

    #[test]
    fn string_readers_preserve_text_and_raw_bytes() {
        let input = b"Perry \xf0\x9f\xa6\x86";
        let ptr = perry_runtime::js_string_from_bytes(input.as_ptr(), input.len() as u32);

        assert_eq!(
            unsafe { string_from_header(ptr) }.as_deref(),
            Some("Perry \u{1f986}")
        );
        assert_eq!(
            unsafe { string_from_header_lossy(ptr) }.as_deref(),
            Some("Perry \u{1f986}")
        );
        assert_eq!(
            unsafe { map_string_header_bytes(ptr, <[u8]>::to_vec) }.as_deref(),
            Some(input.as_slice())
        );

        let invalid = b"\xff";
        let ptr = perry_runtime::js_string_from_bytes(invalid.as_ptr(), invalid.len() as u32);
        assert!(unsafe { string_from_header(ptr) }.is_none());
        assert_eq!(
            unsafe { string_from_header_lossy(ptr) }.as_deref(),
            Some("\u{fffd}")
        );
        assert_eq!(
            unsafe { map_string_header_bytes(ptr, <[u8]>::to_vec) }.as_deref(),
            Some(invalid.as_slice())
        );
    }
}
