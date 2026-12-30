//! A value of each native representation, as the lowering hands it on.

use super::*;

pub(super) fn i32_lowered(value: String) -> LoweredValue {
    LoweredValue::i32(value)
}

pub(super) fn i8_lowered(value: String) -> LoweredValue {
    LoweredValue::i8(value)
}

pub(super) fn i16_lowered(value: String) -> LoweredValue {
    LoweredValue::i16(value)
}

pub(super) fn i64_lowered(value: String) -> LoweredValue {
    LoweredValue::i64(value)
}

pub(super) fn u32_lowered(value: String) -> LoweredValue {
    LoweredValue::u32(value)
}

pub(super) fn u8_lowered(value: String) -> LoweredValue {
    LoweredValue::u8(value)
}

pub(super) fn u16_lowered(value: String) -> LoweredValue {
    LoweredValue::u16(value)
}

pub(super) fn u64_lowered(value: String) -> LoweredValue {
    LoweredValue::u64(value)
}

pub(super) fn usize_lowered(value: String) -> LoweredValue {
    LoweredValue::usize(value)
}

pub(super) fn isize_lowered(value: String) -> LoweredValue {
    LoweredValue::isize(value)
}

pub(super) fn i1_lowered(value: String) -> LoweredValue {
    LoweredValue::i1(value)
}

pub(super) fn f64_lowered(value: String) -> LoweredValue {
    LoweredValue::f64(value)
}

pub(super) fn f32_lowered(value: String) -> LoweredValue {
    LoweredValue::f32(value)
}

pub(super) fn string_ref_lowered(value: String) -> LoweredValue {
    LoweredValue::string_ref(value)
}

pub(super) fn buffer_len_lowered(value: String) -> LoweredValue {
    LoweredValue::buffer_len(value)
}

pub(super) fn handle_id_lowered(value: String) -> LoweredValue {
    LoweredValue::handle_id(value)
}

pub(super) fn js_value_bits_lowered(value: String) -> LoweredValue {
    LoweredValue::js_value_bits(value)
}
