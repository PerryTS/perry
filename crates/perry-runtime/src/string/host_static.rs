//! Host ABI: recognise strings that live outside any host heap.

/// Whether `bits` is a static string: a STRING-tagged word whose pointer is
/// an image string (the compiled program's or the runtime's immutable string
/// section) or the empty-string singleton. Short strings are inline words, not
/// pointers, and answer 0 here; a host already accepts them by tag.
///
/// Static strings live for the executable's lifetime and are never moved or
/// freed, so a host may hold one without tracing it. Heap strings, every
/// other tag, a non-pointer value and an unowned pointer word answer 0.
/// The address is proven by the image bounds first (or exact identity for the
/// empty singleton); no payload of the host is ever dereferenced.
#[cfg(feature = "native-host-objects")]
#[unsafe(no_mangle)]
pub extern "C" fn perry_host_string_is_static_v1(bits: u64) -> i32 {
    if bits & crate::value::TAG_MASK != crate::value::STRING_TAG {
        return 0;
    }
    let addr = (bits & crate::value::POINTER_MASK) as usize;
    i32::from(
        addr == crate::string::js_get_empty_string() as usize
            || crate::value::addr_class::is_static_string_address(addr),
    )
}

#[cfg(all(test, feature = "native-host-objects"))]
#[path = "host_static_tests.rs"]
mod tests;
