//! Which bytes `fs.read`, `fs.write`, their sync forms and the methods of a
//! `FileHandle` move, and where: the arguments behind the buffer, in the order
//! and with the errors of node's `lib/fs.js`.

use crate::gc::{RuntimeHandle, RuntimeHandleScope};
use crate::validators::{
    add_numerical_separator, format_range_received, throw_invalid_arg_type, throw_out_of_range,
    validate_int32, validate_integer, MAX_SAFE_INTEGER,
};
use crate::value::{JSValue, TAG_NULL, TAG_UNDEFINED};

/// Bytes of a buffer; a `position` of `None` is the file's own.
pub(crate) struct IoRange {
    pub(crate) offset: usize,
    pub(crate) length: usize,
    pub(crate) position: Option<u64>,
}

/// The offset, the length and the position, as given or from the options.
pub(crate) struct IoArgs<'s> {
    pub(crate) offset: RuntimeHandle<'s>,
    pub(crate) length: RuntimeHandle<'s>,
    pub(crate) position: RuntimeHandle<'s>,
}

fn jv(value: f64) -> JSValue {
    JSValue::from_bits(value.to_bits())
}

fn is_nullish(value: f64) -> bool {
    jv(value).is_undefined() || jv(value).is_null()
}

/// `typeof value === 'object'`.
pub(crate) fn is_options(value: f64) -> bool {
    jv(value).is_null()
        || jv(value).is_pointer()
            && !crate::object::value_is_callable(value)
            && unsafe { crate::symbol::js_is_symbol(value) } == 0
}

/// `validateObject(value, 'options', kValidateObjectAllowNullable)`.
pub(crate) fn validate_nullable_options(value: f64) {
    if jv(value).is_undefined() {
        throw_invalid_arg_type("options", "of type object", value);
    }
    if !jv(value).is_null() {
        crate::fs::validate::validate_object_options("options", value);
    }
}

/// `options[name]`, or `None` where a destructuring default applies.
pub(crate) fn option_field(options: &RuntimeHandle<'_>, name: &[u8]) -> Option<f64> {
    unsafe { crate::fs::dirent::options_field_value(options.get_nanbox_f64(), name) }
        .filter(|value| !value.is_undefined())
        .map(|value| f64::from_bits(value.bits()))
}

/// `data.byteLength - offset`, for an offset of any type.
fn length_behind(data: &RuntimeHandle<'_>, offset: &RuntimeHandle<'_>) -> f64 {
    let byte_length = crate::fs::view_byte_length_get(data.get_nanbox_f64());
    unsafe { crate::value::js_dynamic_sub(byte_length, offset.get_nanbox_f64()) }
}

impl<'s> IoArgs<'s> {
    pub(crate) fn given(
        scope: &'s RuntimeHandleScope,
        [offset, length, position]: [f64; 3],
    ) -> Self {
        Self {
            offset: scope.root_nanbox_f64(offset),
            length: scope.root_nanbox_f64(length),
            position: scope.root_nanbox_f64(position),
        }
    }

    /// `({ offset = 0, length = buffer.byteLength - offset, position = null } = options ?? {})`
    pub(crate) fn from_options(
        scope: &'s RuntimeHandleScope,
        data: &RuntimeHandle<'_>,
        options: f64,
    ) -> Self {
        let options = scope.root_nanbox_f64(options);
        let offset = scope.root_nanbox_f64(option_field(&options, b"offset").unwrap_or(0.0));
        // Only a view reaches the range; anything else is refused before it.
        let length = option_field(&options, b"length").unwrap_or_else(|| {
            if crate::fs::is_view(data.get_nanbox_f64()) {
                length_behind(data, &offset)
            } else {
                0.0
            }
        });
        let length = scope.root_nanbox_f64(length);
        let position = option_field(&options, b"position").unwrap_or(f64::from_bits(TAG_NULL));
        Self {
            offset,
            length,
            position: scope.root_nanbox_f64(position),
        }
    }

    /// `length ??= buffer.byteLength - offset`, which only `FileHandle.read` has.
    pub(crate) fn default_length(&self, data: &RuntimeHandle<'_>) {
        if is_nullish(self.offset.get_nanbox_f64()) {
            self.offset.set_nanbox_f64(0.0);
        }
        // An offset that is no integer throws before its length matters.
        validate_offset(self.offset.get_nanbox_f64());
        if is_nullish(self.length.get_nanbox_f64()) {
            self.length
                .set_nanbox_f64(length_behind(data, &self.offset));
        }
    }

    /// `offset === undefined` alone is 0 in `readSync`: `null` is no integer.
    pub(crate) fn refuse_null_offset(&self) {
        let offset = self.offset.get_nanbox_f64();
        if jv(offset).is_null() {
            validate_integer(offset, "offset", 0.0, MAX_SAFE_INTEGER);
        }
    }

    /// `typeof offset === 'function'` is 0 in `write`, where it can be the callback.
    pub(crate) fn drop_callable_offset(&self) {
        if crate::object::value_is_callable(self.offset.get_nanbox_f64()) {
            self.offset.set_nanbox_f64(0.0);
        }
    }

    /// The range of a read, or `None` for one of no bytes, which node answers
    /// before it looks at the file.
    pub(crate) fn read_range(&self, data: &RuntimeHandle<'_>) -> Option<IoRange> {
        let offset = validate_offset(self.offset.get_nanbox_f64());
        let length = unsafe { crate::value::js_dynamic_bitor(self.length.get_nanbox_f64(), 0.0) };
        let position = read_position(self.position.get_nanbox_f64(), length);
        if length == 0.0 {
            return None;
        }
        let byte_length = byte_length(data);
        if byte_length == 0.0 {
            crate::validators::throw_invalid_arg_value_inspected(
                "buffer",
                "is empty and cannot be written",
                data.get_nanbox_f64(),
            );
        }
        if length < 0.0 {
            throw_out_of_range("length", ">= 0", &format_range_received(length));
        }
        if offset + length > byte_length {
            throw_too_long(byte_length - offset, length);
        }
        Some(IoRange {
            offset: offset as usize,
            length: length as usize,
            position,
        })
    }

    /// The range of a write.
    pub(crate) fn write_range(&self, data: &RuntimeHandle<'_>) -> IoRange {
        let (offset, length) = view_write_extent(
            data,
            self.offset.get_nanbox_f64(),
            self.length.get_nanbox_f64(),
        );
        IoRange {
            offset,
            length,
            position: write_position(self.position.get_nanbox_f64()),
        }
    }
}

/// node's `writeSync` range on an ArrayBufferView. Each `byteLength` is a
/// [[Get]], so an accessor runs, and the range is the one it reported.
pub(crate) fn view_write_extent(
    data: &RuntimeHandle<'_>,
    offset_value: f64,
    length_value: f64,
) -> (usize, usize) {
    // The offset is validated before the default of the length, which reads it.
    let given_length = jv(length_value).is_number().then_some(length_value);
    let offset = validate_offset(offset_value);
    let length = given_length.unwrap_or_else(|| byte_length(data) - offset);
    let byte_length = byte_length(data);
    if offset > byte_length {
        throw_out_of_range(
            "offset",
            &format!("<= {}", format_range_received(byte_length)),
            &format_range_received(offset),
        );
    }
    if length > byte_length - offset {
        throw_too_long(byte_length - offset, length);
    }
    if length < 0.0 {
        throw_out_of_range("length", ">= 0", &format_range_received(length));
    }
    let length = validate_int32(length, "length", 0, i32::MAX);
    (offset as usize, length as usize)
}

/// Where a write goes: node's binding takes a safe integer, and writes at the
/// file's own position for every other value.
pub(crate) fn write_position(value: f64) -> Option<u64> {
    let place = jv(value).is_number() && value.fract() == 0.0;
    (place && (0.0..=MAX_SAFE_INTEGER).contains(&value)).then_some(value as u64)
}

fn validate_offset(value: f64) -> f64 {
    if is_nullish(value) {
        return 0.0;
    }
    validate_integer(value, "offset", 0.0, MAX_SAFE_INTEGER)
}

fn byte_length(data: &RuntimeHandle<'_>) -> f64 {
    crate::builtins::js_number_coerce(crate::fs::view_byte_length_get(data.get_nanbox_f64()))
}

fn throw_too_long(limit: f64, length: f64) -> ! {
    let range = format!(
        "<= {}",
        crate::validators::received::format_received_number(limit)
    );
    throw_out_of_range("length", &range, &format_range_received(length))
}

/// node's `validatePosition`: an integer or a bigint from -1, the file's own
/// position, as `null` and `undefined` are.
fn read_position(value: f64, length: f64) -> Option<u64> {
    if is_nullish(value) {
        return None;
    }
    if !jv(value).is_bigint() {
        if !jv(value).is_number() {
            throw_invalid_arg_type("position", "of type bigint or integer", value);
        }
        let position = validate_integer(value, "position", -1.0, MAX_SAFE_INTEGER);
        return (position >= 0.0).then_some(position as u64);
    }
    let digits = crate::validators::received::bigint_decimal(value);
    let max = i128::from(i64::MAX) - length as i128;
    match digits.parse::<i128>() {
        Ok(position) if (-1..=max).contains(&position) => u64::try_from(position).ok(),
        position => {
            let short = position.is_ok_and(|position| position.unsigned_abs() <= 1 << 32);
            let digits = if short {
                digits
            } else {
                add_numerical_separator(&digits)
            };
            throw_out_of_range(
                "position",
                &format!(">= -1 && <= {max}"),
                &format!("{digits}n"),
            )
        }
    }
}

/// The value of an argument nobody gave.
pub(crate) const ABSENT: f64 = f64::from_bits(TAG_UNDEFINED);
