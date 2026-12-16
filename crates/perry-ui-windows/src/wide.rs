//! Strings for Win32 calls.

/// `text` in UTF-16, ended by a zero.
pub(crate) fn to_wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}
