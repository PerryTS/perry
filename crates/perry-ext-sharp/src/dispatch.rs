//! Method calls on an image whose static type is unknown.
//!
//! `sharp(input).resize(…)` is lowered through the native table
//! (`native_table/media.rs`). An image that came out of a variable, a field or
//! a call of `sharp` as a value reaches the runtime's handle dispatch, which
//! asks this extension. It claims only ids of this crate's images.

use perry_ffi::{
    ErrorKind, Handle, JsValue, StringHeader, handle_exists, throw_with_code, with_handle,
};

use crate::exports::abi;
use crate::*;

unsafe extern "C" {
    fn js_register_handle_method_dispatch_extension(
        f: unsafe extern "C" fn(i64, *const u8, usize, *const f64, usize, *mut f64) -> i32,
    );
    fn js_register_handle_property_dispatch_extension(
        f: unsafe extern "C" fn(i64, *const u8, usize, *mut f64) -> i32,
    );
    fn js_class_method_bind(receiver: f64, name: *const u8, len: usize) -> f64;
}

const METHODS: &[&str] = &[
    "resize",
    "rotate",
    "flip",
    "flop",
    "grayscale",
    "blur",
    "sharpen",
    "extract",
    "autoOrient",
    "extend",
    "trim",
    "composite",
    "jpeg",
    "png",
    "webp",
    "avif",
    "toFile",
    "toBuffer",
    "metadata",
];

/// The methods of `Object.prototype`, which the runtime answers.
const INHERITED: &[&str] = &[
    "hasOwnProperty",
    "isPrototypeOf",
    "propertyIsEnumerable",
    "toLocaleString",
    "toString",
    "valueOf",
];

/// An input that could not be read. The package reports that from `toBuffer`,
/// `toFile` and `metadata`, so the calls before them still need a receiver.
struct Unreadable;

pub(crate) fn register() {
    unsafe {
        js_register_handle_method_dispatch_extension(call_method);
        js_register_handle_property_dispatch_extension(read_property);
    }
}

/// The JS value of the image `handle`.
pub(crate) fn instance(handle: Handle) -> f64 {
    let handle = if handle > 0 {
        handle
    } else {
        publish(Unreadable)
    };
    abi(JsValue::from_handle(handle as u64))
}

fn claims(handle: Handle) -> bool {
    handle > 0
        && handle_exists(handle)
        && (with_handle::<SharpHandle, _, _>(handle, |_| ()).is_some()
            || with_handle::<Unreadable, _, _>(handle, |_| ()).is_some())
}

/// A numeric argument as the native table passes it: NaN when it is absent.
fn number(value: f64) -> f64 {
    let value = JsValue::from_bits(value.to_bits());
    if value.is_number() {
        value.to_number()
    } else {
        f64::NAN
    }
}

unsafe fn call(handle: Handle, name: &str, args: &[f64]) -> Option<f64> {
    let arg = |i: usize| args.get(i).copied().unwrap_or(abi(JsValue::UNDEFINED));
    let promise = |p: *mut Promise| Some(abi(JsValue::from_object_ptr(p)));
    let image = unsafe {
        match name {
            "resize" => js_sharp_resize(handle, number(arg(0)), number(arg(1))),
            "rotate" => js_sharp_rotate(handle, number(arg(0))),
            "flip" => js_sharp_flip(handle),
            "flop" => js_sharp_flop(handle),
            "grayscale" => js_sharp_grayscale(handle),
            "blur" => js_sharp_blur(handle, number(arg(0))),
            "sharpen" => js_sharp_sharpen(handle),
            "extract" => js_sharp_extract(handle, arg(0)),
            "autoOrient" => js_sharp_auto_orient(handle),
            "extend" => js_sharp_extend(handle, arg(0)),
            "trim" => js_sharp_trim(handle),
            "composite" => js_sharp_composite(handle, arg(0)),
            "jpeg" => js_sharp_jpeg(handle, number(arg(0))),
            "png" => js_sharp_png(handle),
            "webp" => js_sharp_webp(handle, number(arg(0))),
            "avif" => js_sharp_avif(handle, number(arg(0))),
            "toBuffer" => return promise(js_sharp_to_buffer(handle)),
            "metadata" => return promise(js_sharp_metadata(handle)),
            "toFile" => return promise(js_sharp_to_file(handle, string_ptr(arg(0)))),
            _ => return None,
        }
    };
    Some(instance(if image > 0 { image } else { handle }))
}

/// A heap string for a string argument (short or heap), or null.
fn string_ptr(value: f64) -> *const StringHeader {
    match JsValue::from_bits(value.to_bits()).to_owned_string() {
        Some(s) => alloc_string(&s).as_raw(),
        None => std::ptr::null(),
    }
}

/// # Safety
/// `name` and `args` are live for the call, and `out` takes one `f64`.
unsafe extern "C" fn call_method(
    handle: i64,
    name: *const u8,
    name_len: usize,
    args: *const f64,
    args_len: usize,
    out: *mut f64,
) -> i32 {
    unsafe {
        if name.is_null() || out.is_null() || !claims(handle) {
            return 0;
        }
        let Ok(name) = std::str::from_utf8(std::slice::from_raw_parts(name, name_len)) else {
            return 0;
        };
        let args = if args.is_null() {
            &[]
        } else {
            std::slice::from_raw_parts(args, args_len)
        };
        match call(handle, name, args) {
            Some(value) => {
                *out = value;
                1
            }
            None if INHERITED.contains(&name) => 0,
            None => throw_with_code(
                &format!("{name} is not a function"),
                "",
                ErrorKind::TypeError,
            ),
        }
    }
}

/// # Safety
/// `name` is live for the call, and `out` takes one `f64`.
unsafe extern "C" fn read_property(
    handle: i64,
    name: *const u8,
    name_len: usize,
    out: *mut f64,
) -> i32 {
    unsafe {
        if name.is_null() || out.is_null() || !claims(handle) {
            return 0;
        }
        let bytes = std::slice::from_raw_parts(name, name_len);
        if !METHODS.iter().any(|method| method.as_bytes() == bytes) {
            return 0;
        }
        *out = js_class_method_bind(instance(handle), name, name_len);
        1
    }
}
