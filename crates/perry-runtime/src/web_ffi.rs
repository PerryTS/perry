//! Values that cross a `--target web-runtime` `declare function` import.
//!
//! `perry-host.js` decodes numbers and tags from the raw word itself. It asks these
//! exports for what lives in linear memory, and copies it out before the next call.
//!
//! A function of the program reaches the page inside that JSON as a marker string,
//! [`MARK`] then `<id>,<length>`, and the host makes a JavaScript function of it that
//! calls [`perry_web_ffi_call`]. The id roots the closure until the host releases it.
//! A program string that starts with [`MARK`] gains one more, which the host removes.

use crate::closure::{ClosureHeader, JsThis};
use crate::gc::{self, RuntimeHandleScope};
use crate::promise::{js_promise_new, js_promise_reject, js_promise_resolve, Promise};
use crate::value::{js_nanbox_get_pointer, js_nanbox_pointer, JSValue, SHORT_STRING_MAX_LEN};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

#[cfg(test)]
mod tests;
#[cfg(test)]
use tests::page::*;

/// U+FDD0, a noncharacter: no text a program means to show starts with it.
const MARK: &[u8] = "\u{FDD0}".as_bytes();

#[derive(Default)]
struct Functions {
    /// Ids start at 1: the host calls id 0 to close a frame without calling anything.
    last_id: i32,
    /// The ids given out by the copies in progress.
    fresh: Vec<i32>,
    /// The closures handed out, by id, and the id of each closure by its bits.
    live: HashMap<i32, f64>,
    ids: HashMap<u64, i32>,
    /// One frame of `this` and arguments per call in progress, innermost last.
    frames: Vec<Vec<f64>>,
}

crate::perry_thread_local! {
    static TEXT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    /// The program's promise for each page promise it awaits, by the id the host knows.
    static AWAITED: RefCell<Vec<(u32, f64)>> = const { RefCell::new(Vec::new()) };
    static NEXT_ID: Cell<u32> = const { Cell::new(0) };
    static FUNCTIONS: RefCell<Functions> = RefCell::default();
    static STATUS: Cell<i32> = const { Cell::new(0) };
}

// `perry-host.js` documents each reply. A page error is thrown into the program.
#[cfg(not(test))]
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
    register();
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
    FUNCTIONS.with(|functions| {
        let functions = &mut *functions.borrow_mut();
        let mut moved = false;
        for closure in functions.live.values_mut() {
            moved |= visitor.visit_nanbox_f64_slot(closure);
        }
        if moved {
            functions.ids = functions
                .live
                .iter()
                .map(|(id, closure)| (closure.to_bits(), *id))
                .collect();
        }
        for frame in &mut functions.frames {
            for word in frame {
                visitor.visit_nanbox_f64_slot(word);
            }
        }
    });
}

fn register() {
    crate::gc::gc_register_mutable_root_scanner_named_once("crate::web_ffi::scan", scan);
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
pub unsafe extern "C-unwind" fn perry_web_ffi_text(bits: u64) -> u64 {
    let value = f64::from_bits(bits);
    let mut scratch = [0; SHORT_STRING_MAX_LEN];
    if let Some((data, len)) = crate::string::str_bytes_from_jsvalue(value, &mut scratch) {
        if data.is_null() {
            return 0;
        }
        return hold(std::slice::from_raw_parts(data, len as usize));
    }
    json(value).unwrap_or_else(|thrown| crate::exception::throw_program_value(thrown))
}

/// The held JSON of `value`, 0 when it has none, or what making it threw.
fn json(value: f64) -> Result<u64, f64> {
    let start = FUNCTIONS.with(|functions| functions.borrow().fresh.len());
    // The host already holds the words of the later arguments, so nothing may move.
    gc::gc_suppress();
    let outcome = crate::exception::catch_js_throw(|| unsafe {
        let replacer = crate::closure::js_closure_alloc(crate::fn_info!(mark_functions, 2), 0);
        let json = crate::json::js_json_stringify_with_replacer(value, 0, replacer as i64);
        if json.is_null() {
            return 0;
        }
        let data = (json as *const u8).add(std::mem::size_of::<crate::StringHeader>());
        hold(std::slice::from_raw_parts(data, (*json).byte_len as usize))
    });
    gc::gc_unsuppress();
    let fresh = FUNCTIONS.with(|functions| functions.borrow_mut().fresh.split_off(start));
    if outcome.is_err() {
        // The page never sees these, so it would never release them.
        for id in fresh {
            perry_web_ffi_release(id);
        }
    } else if !fresh.is_empty() {
        // The page can call in from now on, so the program must not end with its entry.
        #[cfg(not(test))]
        crate::event_pump::js_set_event_loop_host_driven(1);
    }
    outcome
}

extern "C" fn mark_functions(_: *const ClosureHeader, _: JsThis, _key: f64, value: f64) -> f64 {
    let marked = if crate::web_state::is_callback(value) {
        hand_out(value).map(|(id, length)| {
            let mut text = MARK.to_vec();
            text.extend_from_slice(format!("{id},{length}").as_bytes());
            text
        })
    } else {
        crate::string::with_string_value_bytes(value, |bytes| {
            bytes.starts_with(MARK).then(|| [MARK, bytes].concat())
        })
        .flatten()
    };
    match marked {
        Some(text) => crate::value::js_nanbox_string(crate::string::js_string_from_bytes(
            text.as_ptr(),
            text.len() as u32,
        ) as i64),
        None => value,
    }
}

/// The id the page knows `callback` by, and its `length`. One closure keeps one id
/// while it is handed out, so the page sees the same function each time.
fn hand_out(callback: f64) -> Option<(i32, u32)> {
    let ptr = crate::value::js_nanbox_get_pointer(callback) as *const ClosureHeader;
    let length = crate::closure::closure_length(ptr).unwrap_or(0);
    register();
    let id = FUNCTIONS.with(|functions| {
        let functions = &mut *functions.borrow_mut();
        if let Some(&id) = functions.ids.get(&callback.to_bits()) {
            return Some(id);
        }
        let id = functions.last_id.checked_add(1)?;
        functions.last_id = id;
        functions.live.insert(id, callback);
        functions.ids.insert(callback.to_bits(), id);
        functions.fresh.push(id);
        Some(id)
    })?;
    Some((id, length))
}

/// Unroots the closure behind `id`, once the page holds no function for it.
#[unsafe(no_mangle)]
pub extern "C" fn perry_web_ffi_release(id: i32) -> i32 {
    FUNCTIONS.with(|functions| {
        let functions = &mut *functions.borrow_mut();
        let Some(closure) = functions.live.remove(&id) else {
            return 0;
        };
        functions.ids.remove(&closure.to_bits());
        1
    })
}

/// The closure behind `id`, for a function the page passes back; `undefined` once released.
#[unsafe(no_mangle)]
pub extern "C" fn perry_web_ffi_closure(id: i32) -> u64 {
    closure(id).map_or(crate::value::TAG_UNDEFINED, f64::to_bits)
}

fn closure(id: i32) -> Option<f64> {
    FUNCTIONS.with(|functions| functions.borrow().live.get(&id).copied())
}

/// Opens the frame of the next [`perry_web_ffi_call`]: its `this`, then its arguments,
/// each pushed with [`perry_web_ffi_argument`].
#[unsafe(no_mangle)]
pub extern "C" fn perry_web_ffi_arguments() {
    register();
    FUNCTIONS.with(|functions| functions.borrow_mut().frames.push(Vec::new()));
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_web_ffi_argument(word: u64) {
    FUNCTIONS.with(|functions| {
        if let Some(frame) = functions.borrow_mut().frames.last_mut() {
            frame.push(f64::from_bits(word));
        }
    });
}

/// Calls the closure behind `id` with the open frame, and closes it. The result is
/// [`perry_web_ffi_status`]: 0 its return value, 1 the value it threw, 2 the
/// `address << 32 | length` of `{"name", "message"}` of the error it threw, 3 an
/// `id` that was released, 4 and 5 the held JSON of a value as in 0 and 1. Making the
/// JSON can run the program too, so it happens before this returns.
#[unsafe(no_mangle)]
pub extern "C" fn perry_web_ffi_call(id: i32) -> u64 {
    let (status, word) = call(id);
    FUNCTIONS.with(|functions| functions.borrow_mut().frames.pop());
    STATUS.with(|cell| cell.set(status));
    word
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_web_ffi_status() -> i32 {
    STATUS.with(Cell::get)
}

fn call(id: i32) -> (i32, u64) {
    let Some(callback) = closure(id) else {
        return (3, crate::value::TAG_UNDEFINED);
    };
    // The frame stays rooted, and in place, while the body reads it.
    let (args, count) = FUNCTIONS.with(|functions| {
        let functions = functions.borrow();
        let frame = functions.frames.last().map_or(&[][..], Vec::as_slice);
        (frame.as_ptr(), frame.len())
    });
    let outcome = crate::exception::catch_js_throw(|| unsafe {
        let this = if count == 0 {
            JsThis::UNDEFINED
        } else {
            JsThis::from_f64(*args)
        };
        let ptr = crate::value::js_nanbox_get_pointer(callback);
        crate::closure::js_closure_call_array(
            ptr,
            this,
            args.add(count.min(1)),
            count.saturating_sub(1) as i64,
        )
    });
    let (status, value) = match outcome {
        Ok(value) => (0, value),
        Err(thrown) if crate::error::is_error_like(thrown) => return (2, hold(&describe(thrown))),
        Err(thrown) => (1, thrown),
    };
    if !JSValue::from_bits(value.to_bits()).is_pointer() {
        return (status, value.to_bits());
    }
    match json(value) {
        Ok(held) => (status + 4, held),
        Err(thrown) => (2, hold(&describe(thrown))),
    }
}

/// `{"name":…,"message":…}` of an error, which the page rebuilds as its own class.
fn describe(error: f64) -> Vec<u8> {
    let scope = RuntimeHandleScope::new();
    let error = scope.root_nanbox_f64(error);
    let mut json = b"{".to_vec();
    for (index, key) in ["name", "message"].into_iter().enumerate() {
        let text = crate::exception::catch_js_throw(|| unsafe {
            let error = error.get_nanbox_f64();
            let value = crate::value::js_get_property(error, key.as_ptr() as i64, key.len() as i64);
            let text = crate::value::js_jsvalue_to_string(value);
            crate::string::string_as_str(text).to_owned()
        })
        .unwrap_or_default();
        if index > 0 {
            json.push(b',');
        }
        json.extend_from_slice(format!("\"{key}\":").as_bytes());
        quote(&text, &mut json);
    }
    json.push(b'}');
    json
}

fn quote(text: &str, json: &mut Vec<u8>) {
    json.push(b'"');
    for c in text.chars() {
        match c {
            '"' => json.extend_from_slice(b"\\\""),
            '\\' => json.extend_from_slice(b"\\\\"),
            c if (c as u32) < 0x20 => {
                json.extend_from_slice(format!("\\u{:04x}", c as u32).as_bytes())
            }
            c => json.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes()),
        }
    }
    json.push(b'"');
}

/// Forgets every function handed out; the page's copies then report a released id.
pub(crate) fn dispose() {
    FUNCTIONS.with(|functions| {
        let functions = &mut *functions.borrow_mut();
        functions.live.clear();
        functions.ids.clear();
    });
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
