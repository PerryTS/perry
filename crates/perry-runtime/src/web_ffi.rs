//! Values that cross a `--target web-runtime` `declare function` import.
//!
//! `perry-host.js` decodes numbers and tags from the raw word itself. It asks these
//! exports for what lives in linear memory, and copies it out before the next call.

use crate::gc::{self, RuntimeHandleScope};
use crate::promise::{js_promise_new, js_promise_reject, js_promise_resolve, Promise};
use crate::value::{js_nanbox_get_pointer, js_nanbox_pointer, JSValue, SHORT_STRING_MAX_LEN};
use std::cell::{Cell, RefCell};

crate::perry_thread_local! {
    static TEXT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    /// The program's promise for each page promise it awaits, by the id the host knows.
    static AWAITED: RefCell<Vec<(u32, f64)>> = const { RefCell::new(Vec::new()) };
    static NEXT_ID: Cell<u32> = const { Cell::new(0) };
}

// `perry-host.js` documents each reply. A page error is thrown into the program.
#[link(wasm_import_module = "ffi_page")]
unsafe extern "C" {
    fn perry_page_string(value: u64) -> u64;
    fn perry_page_json(value: u64, indent: *const u8, indent_len: usize) -> i32;
    fn perry_page_await(value: u64, id: u32) -> i32;
    fn perry_page_settled(out: *mut Settled) -> i32;
}

#[repr(C)]
#[derive(Default)]
struct Settled {
    id: u32,
    kind: i32,
    value: u64,
}

const FULFILLED: i32 = -2;

/// Lets the runtime ask the page about its objects. The host calls it before `_start`;
/// only a program with `declare function` imports links it.
#[unsafe(no_mangle)]
pub extern "C" fn perry_web_ffi_install() {
    crate::value::js_set_handle_to_string(page_string);
    crate::json::page_handle::install(page_json);
    crate::promise::js_register_foreign_promise_adapter(adopt);
}

extern "C" fn page_string(value: f64) -> *mut crate::StringHeader {
    let string = unsafe { perry_page_string(value.to_bits()) };
    JSValue::from_bits(string).as_string_ptr().cast_mut()
}

fn page_json(value: f64, indent: &str) -> Option<String> {
    let length = unsafe { perry_page_json(value.to_bits(), indent.as_ptr(), indent.len()) };
    (length >= 0).then(|| TEXT.with(|text| String::from_utf8_lossy(&text.borrow()).into_owned()))
}

/// A promise that settles with the page's, or `value` itself when it has no `then`.
extern "C" fn adopt(value: f64) -> f64 {
    let id = NEXT_ID.with(Cell::get);
    if unsafe { perry_page_await(value.to_bits(), id) } == 0 {
        return value;
    }
    NEXT_ID.with(|next| next.set(id.wrapping_add(1)));
    gc::gc_register_mutable_root_scanner_named_once("crate::web_ffi::scan", scan);
    crate::stdlib_pump::js_register_aux_pump(settle);
    crate::stdlib_pump::js_register_aux_has_active(has_awaited);
    let promise = js_nanbox_pointer(js_promise_new() as i64);
    AWAITED.with(|awaited| awaited.borrow_mut().push((id, promise)));
    promise
}

fn scan(visitor: &mut gc::RuntimeRootVisitor<'_>) {
    AWAITED.with(|awaited| {
        for (_, promise) in awaited.borrow_mut().iter_mut() {
            visitor.visit_nanbox_f64_slot(promise);
        }
    });
}

extern "C" fn has_awaited() -> i32 {
    AWAITED.with(|awaited| !awaited.borrow().is_empty()) as i32
}

extern "C" fn settle() -> i32 {
    let mut count = 0;
    let mut settled = Settled::default();
    while unsafe { perry_page_settled(&mut settled) } != 0 {
        let Some(promise) = AWAITED.with(|awaited| {
            let mut awaited = awaited.borrow_mut();
            let at = awaited.iter().position(|(id, _)| *id == settled.id)?;
            Some(awaited.swap_remove(at).1)
        }) else {
            continue;
        };
        count += 1;
        let scope = RuntimeHandleScope::new();
        let promise = scope.root_nanbox_f64(promise);
        let value = if settled.kind == FULFILLED {
            f64::from_bits(settled.value)
        } else {
            reason(settled.kind, settled.value)
        };
        let promise = js_nanbox_get_pointer(promise.get_nanbox_f64()) as *mut Promise;
        if settled.kind == FULFILLED {
            js_promise_resolve(promise, value);
        } else {
            js_promise_reject(promise, value);
        }
    }
    count
}

/// The error of class `kind` (an `ERROR_KIND_*`) with `value` as its message, or
/// `value` itself when negative.
fn reason(kind: i32, value: u64) -> f64 {
    let value = f64::from_bits(value);
    if kind < 0 {
        return value;
    }
    let error = crate::error::js_error_new_kind_from_value(kind as u32, value);
    f64::from_bits(JSValue::pointer(error.cast()).bits())
}

fn hold(bytes: &[u8]) -> u64 {
    TEXT.with(|text| {
        let mut text = text.borrow_mut();
        text.clear();
        text.extend_from_slice(bytes);
        (text.as_ptr() as u64) << 32 | text.len() as u64
    })
}

/// The UTF-8 of a string, or the JSON of an object or array, as `address << 32 | length`.
///
/// # Safety
/// `bits` must be a live value of this program.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_web_ffi_text(bits: u64) -> u64 {
    let value = f64::from_bits(bits);
    let mut scratch = [0; SHORT_STRING_MAX_LEN];
    if let Some((data, len)) = crate::string::str_bytes_from_jsvalue(value, &mut scratch) {
        if data.is_null() {
            return 0;
        }
        return hold(std::slice::from_raw_parts(data, len as usize));
    }
    // The host already holds the words of the later arguments, so nothing may move.
    crate::gc::gc_suppress();
    let json = crate::json::js_json_stringify(value, 0);
    let held = if json.is_null() {
        0
    } else {
        let data = (json as *const u8).add(std::mem::size_of::<crate::StringHeader>());
        hold(std::slice::from_raw_parts(data, (*json).byte_len as usize))
    };
    crate::gc::gc_unsuppress();
    held
}

/// Ends a [`perry_web_ffi_text`] that threw.
#[unsafe(no_mangle)]
pub extern "C" fn perry_web_ffi_text_failed() {
    crate::gc::gc_unsuppress();
}

/// The argument count of a spread call, whose arguments arrive as one array.
///
/// # Safety
/// `array` must be a live array of this program.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_web_ffi_count(array: u64) -> u32 {
    crate::array::js_array_length(argument_array(array))
}

/// One argument of a spread call.
///
/// # Safety
/// `array` must be a live array of this program.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_web_ffi_element(array: u64, index: u32) -> u64 {
    crate::array::js_array_get_f64(argument_array(array), index).to_bits()
}

fn argument_array(bits: u64) -> *const crate::array::ArrayHeader {
    crate::value::js_nanbox_get_pointer(f64::from_bits(bits)) as *const crate::array::ArrayHeader
}

/// Room for a `length`-byte string the host is about to return.
#[unsafe(no_mangle)]
pub extern "C" fn perry_web_ffi_reserve(length: usize) -> *mut u8 {
    TEXT.with(|text| {
        let mut text = text.borrow_mut();
        text.resize(length, 0);
        text.as_mut_ptr()
    })
}

/// The string value of the bytes written to [`perry_web_ffi_reserve`].
#[unsafe(no_mangle)]
pub extern "C" fn perry_web_ffi_string() -> u64 {
    TEXT.with(|text| {
        let text = text.borrow();
        let string = crate::string::js_string_from_bytes(text.as_ptr(), text.len() as u32);
        JSValue::string_ptr(string).bits()
    })
}

/// Throws the [`reason`] a host function failed with into the program.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn perry_web_ffi_throw(kind: i32, value: u64) -> ! {
    crate::exception::throw_program_value(reason(kind, value))
}
