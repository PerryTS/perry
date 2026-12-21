//! tvOS has no `UIPasteboard`: a read is `undefined` and a write does nothing.

pub fn read() -> f64 {
    f64::from_bits(0x7FFC_0000_0000_0001)
}

pub fn write(_text_ptr: *const u8) {}
