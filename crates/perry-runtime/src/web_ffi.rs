//! Values that cross a `--target web-runtime` `declare function` import.
//!
//! `perry-host.js` decodes numbers and tags from the raw word itself. It asks these
//! exports for what lives in linear memory, and copies it out before the next call.
//!
//! A function of the program reaches the page inside that JSON as a marker string,
//! [`MARK`] then `<id>,<length>`, and the host makes a JavaScript function of it that
//! calls [`perry_web_ffi_call`]. The id roots the closure until the host releases it.
//! A program string that starts with [`MARK`] gains one more, which the host removes.
//!
//! An object of the page is an ordinary object here ([`PAGE_OBJECT`]) whose payload is
//! the id the host keeps it under. Its prototype asks the page for its text, its JSON
//! and its `then`. [`sweep`] tells the host which ids the collector has freed.
//! [`members`] reads, calls and iterates it on the page.

use crate::closure::{ClosureHeader, JsThis};
use crate::gc::{self, RuntimeHandleScope};
use crate::native_payload::{self, NativePayloadFamily, PayloadPrototype};
use crate::promise::{js_promise_new, js_promise_reject, js_promise_resolve, Promise};
use crate::value::{js_nanbox_get_pointer, js_nanbox_pointer, JSValue, SHORT_STRING_MAX_LEN};
use std::cell::{Cell, RefCell};
use table::IdTable;

pub(crate) mod members;
mod table;
#[cfg(test)]
mod tests;
#[cfg(test)]
use tests::page::*;

/// U+FDD0, a noncharacter: no text a program means to show starts with it.
const MARK: &[u8] = "\u{FDD0}".as_bytes();

#[derive(Default)]
struct Functions {
    /// The ids given out by the copies in progress.
    fresh: Vec<i32>,
    /// The closures handed out, by id, and the id of each closure by its bits. Ids
    /// start at 1: the host calls id 0 to close a frame without calling anything.
    live: IdTable,
    ids: crate::fast_hash::PtrHashMap<u64, i32>,
    /// One frame of `this` and arguments per call in progress, innermost last. Each
    /// keeps its own buffer, because [`call`] reads it in place while a nested call
    /// pushes the next; a closed frame's buffer waits in `spare` for the next call.
    frames: Vec<Vec<f64>>,
    spare: Vec<Vec<f64>>,
}

const MAX_FUNCTION_ID: u32 = i32::MAX as u32;

#[derive(Default)]
struct Pages {
    /// The `WeakRef` of each page object the program was given, by id.
    live: IdTable,
    /// The size of `live` that runs the next [`sweep`].
    sweep_at: usize,
}

// The shape every page object after the first is born in.
crate::birth_memo!(static PAGE_BIRTH);

/// What one page object is taken to cost the page, so holding many drives a collection.
const PAGE_OBJECT_BYTES: usize = 1024;
const MIN_SWEEP: usize = 64;

crate::perry_thread_local! {
    static TEXT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    /// The program's promise for each page promise it awaits, by the id the host knows.
    static AWAITED: RefCell<Vec<(u32, f64)>> = const { RefCell::new(Vec::new()) };
    static NEXT_ID: Cell<u32> = const { Cell::new(0) };
    static FUNCTIONS: RefCell<Functions> = RefCell::default();
    static PAGES: RefCell<Pages> = RefCell::default();
    static STATUS: Cell<i32> = const { Cell::new(0) };
    static REGISTERED: Cell<bool> = const { Cell::new(false) };
}

// `perry-host.js` documents each reply. A page error is thrown into the program.
#[cfg(not(test))]
#[link(wasm_import_module = "ffi_page")]
unsafe extern "C" {
    fn perry_page_string(page: u32) -> u64;
    fn perry_page_json(page: u32) -> i32;
    fn perry_page_thenable(page: u32) -> i32;
    fn perry_page_await(page: u32, id: u32);
    fn perry_page_release(page: u32);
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

static PAGE_OBJECT: NativePayloadFamily = NativePayloadFamily {
    class_id: crate::native_class_ids::PAGE_OBJECT,
    links_owner: false,
    name: "PageObject",
    constructor_export: None,
    constructor_length: 0,
    install_prototype: install_page_object,
};

fn install_page_object(proto: &mut PayloadPrototype) {
    use crate::codegen_abi::FN_BUILTIN;
    proto.method(
        "toString",
        crate::fn_info!(page_to_string, 0; with_declared(0), with_flags(FN_BUILTIN)),
        0,
    );
    proto.method(
        "toJSON",
        crate::fn_info!(page_to_json, 0; with_declared(0), with_flags(FN_BUILTIN)),
        0,
    );
    proto.getter(
        "then",
        crate::fn_info!(page_then, 0; with_declared(0), with_flags(FN_BUILTIN)),
    );
}

/// The id the host keeps the page object `value` under.
fn page_id(value: f64) -> Option<u32> {
    let id = unsafe { native_payload::payload_mut::<u32>(value, &PAGE_OBJECT) };
    id.ok().map(|id| *id)
}

/// [`page_id`] of a receiver.
fn this_page(this: JsThis) -> u32 {
    page_id(this.as_f64()).unwrap_or_else(|| {
        let message = b"the receiver is not an object of the page";
        let message = crate::string::js_string_from_bytes(message.as_ptr(), message.len() as u32);
        crate::exception::throw_core(crate::error::CoreError::type_error(message))
    })
}

extern "C" fn page_to_string(_: *const ClosureHeader, this: JsThis) -> f64 {
    f64::from_bits(unsafe { perry_page_string(this_page(this)) })
}

/// The program's copy of the page's JSON, or `undefined` for a value that has none.
extern "C" fn page_to_json(_: *const ClosureHeader, this: JsThis) -> f64 {
    if unsafe { perry_page_json(this_page(this)) } < 0 {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    let text = f64::from_bits(perry_web_ffi_string());
    let text = js_nanbox_get_pointer(text) as *const crate::StringHeader;
    f64::from_bits(unsafe { crate::json::js_json_parse(text) }.bits())
}

/// A getter, so `await` takes a page object that is no promise as the value it is.
extern "C" fn page_then(_: *const ClosureHeader, this: JsThis) -> f64 {
    if unsafe { perry_page_thenable(this_page(this)) } == 0 {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    let info = crate::fn_info!(page_settle_into, 2);
    js_nanbox_pointer(crate::closure::js_closure_alloc(info, 0) as i64)
}

extern "C" fn page_settle_into(
    _: *const ClosureHeader,
    this: JsThis,
    on_fulfilled: f64,
    on_rejected: f64,
) -> f64 {
    let page = this_page(this);
    let scope = RuntimeHandleScope::new();
    let handlers = [on_fulfilled, on_rejected].map(|handler| scope.root_nanbox_f64(handler));
    let promise = scope.root_nanbox_f64(js_nanbox_pointer(js_promise_new() as i64));
    let id = NEXT_ID.with(|next| next.replace(next.get().wrapping_add(1)));
    unsafe { perry_page_await(page, id) };
    register();
    crate::stdlib_pump::js_register_aux_pump(settle);
    crate::stdlib_pump::js_register_aux_has_active(has_awaited);
    AWAITED.with(|awaited| awaited.borrow_mut().push((id, promise.get_nanbox_f64())));
    let [on_fulfilled, on_rejected] = handlers.map(|handler| {
        let handler = handler.get_nanbox_f64();
        if crate::web_state::is_callback(handler) {
            js_nanbox_get_pointer(handler) as *const ClosureHeader
        } else {
            std::ptr::null()
        }
    });
    let promise = js_nanbox_get_pointer(promise.get_nanbox_f64()) as *mut Promise;
    js_nanbox_pointer(crate::promise::js_promise_then(promise, on_fulfilled, on_rejected) as i64)
}

/// The id of the page object `bits` names, 0 for any other object.
#[unsafe(no_mangle)]
pub extern "C" fn perry_web_ffi_page_id(bits: u64) -> u32 {
    page_id(f64::from_bits(bits)).unwrap_or(0)
}

/// The program's object for the page object `id`, or `undefined` once it was collected.
#[unsafe(no_mangle)]
pub extern "C" fn perry_web_ffi_page_object(id: u32) -> u64 {
    let weak = PAGES.with(|pages| pages.borrow().live.get(id));
    weak.map_or(crate::value::TAG_UNDEFINED, |weak| {
        crate::weakref::js_weakref_deref(weak).to_bits()
    })
}

/// Makes the program's object for a page object the host stores under the id that
/// [`perry_web_ffi_page_id`] then gives.
#[unsafe(no_mangle)]
pub extern "C" fn perry_web_ffi_page_new() -> u64 {
    register();
    members::OPS.set(&members::PAGE_OPS);
    sweep();
    let Some(id) = PAGES.with(|pages| pages.borrow().live.next_id(u32::MAX)) else {
        return crate::value::TAG_UNDEFINED;
    };
    let scope = RuntimeHandleScope::new();
    let object = native_payload::alloc_memo(&PAGE_OBJECT, id, PAGE_OBJECT_BYTES, &PAGE_BIRTH);
    let object = scope.root_nanbox_f64(object);
    // The page answers reads the object's shape cannot (`members::read`).
    unsafe {
        crate::object::proto_validity::mark_exotic_read_receiver(js_nanbox_get_pointer(
            object.get_nanbox_f64(),
        ) as usize)
    };
    let weak = crate::weakref::js_weakref_new(object.get_nanbox_f64());
    let weak = js_nanbox_pointer(weak as i64);
    let stored = PAGES.with(|pages| pages.borrow_mut().live.insert(weak, u32::MAX));
    debug_assert_eq!(stored, Some(id));
    object.get_nanbox_u64()
}

/// Releases the page objects whose `WeakRef` the collector has cleared. Running only
/// when the table has doubled keeps the cost of each new object constant.
fn sweep() {
    PAGES.with(|pages| {
        let pages = &mut *pages.borrow_mut();
        if pages.live.len() < pages.sweep_at.max(MIN_SWEEP) {
            return;
        }
        pages.live.retain(|id, weak| {
            let alive = !crate::weakref::weakref_is_cleared(weak);
            if !alive {
                unsafe { perry_page_release(id) };
            }
            alive
        });
        pages.sweep_at = pages.live.len() * 2;
    });
}

fn scan(visitor: &mut gc::RuntimeRootVisitor<'_>) {
    AWAITED.with(|awaited| {
        for (_, promise) in awaited.borrow_mut().iter_mut() {
            visitor.visit_nanbox_f64_slot(promise);
        }
    });
    PAGES.with(|pages| {
        for weak in pages.borrow_mut().live.slots_mut() {
            visitor.visit_nanbox_f64_slot(weak);
        }
    });
    FUNCTIONS.with(|functions| {
        let functions = &mut *functions.borrow_mut();
        let mut moved = false;
        for closure in functions.live.slots_mut() {
            moved |= visitor.visit_nanbox_f64_slot(closure);
        }
        if moved {
            functions.ids.clear();
            let live = functions.live.iter();
            functions
                .ids
                .extend(live.map(|(id, closure)| (closure.to_bits(), id as i32)));
        }
        for frame in &mut functions.frames {
            for word in frame {
                visitor.visit_nanbox_f64_slot(word);
            }
        }
    });
}

/// Every crossing calls this; the registry is searched only on the first.
fn register() {
    if !REGISTERED.with(|registered| registered.replace(true)) {
        crate::gc::gc_register_mutable_root_scanner_named_once("crate::web_ffi::scan", scan);
    }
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

/// The tape of `bits` ([`crate::json::ffi_tape`]) as `address << 32 | length`, or 0
/// when it takes [`perry_web_ffi_text`]'s JSON instead.
///
/// # Safety
/// `bits` must be a live value of this program.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_web_ffi_tape(bits: u64) -> u64 {
    let start = FUNCTIONS.with(|functions| functions.borrow().fresh.len());
    gc::gc_suppress();
    let written = TEXT.with(|text| {
        let mut text = text.borrow_mut();
        text.clear();
        crate::json::ffi_tape::write_tape(bits, &mut text, &mut hand_out)
            .then(|| (text.as_ptr() as u64) << 32 | text.len() as u64)
    });
    gc::gc_unsuppress();
    let fresh = FUNCTIONS.with(|functions| functions.borrow_mut().fresh.split_off(start));
    match written {
        // The JSON that follows hands the same closures out again.
        None => {
            for id in fresh {
                perry_web_ffi_release(id);
            }
            0
        }
        Some(packed) => {
            if !fresh.is_empty() {
                #[cfg(not(test))]
                crate::event_pump::js_set_event_loop_host_driven(1);
            }
            packed
        }
    }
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
        let id = functions.live.insert(callback, MAX_FUNCTION_ID)? as i32;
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
        let Some(closure) = u32::try_from(id)
            .ok()
            .and_then(|id| functions.live.remove(id))
        else {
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
    let id = u32::try_from(id).ok()?;
    FUNCTIONS.with(|functions| functions.borrow().live.get(id))
}

/// Opens the frame of the next [`perry_web_ffi_call`]: its `this`, then its arguments,
/// each pushed with [`perry_web_ffi_argument`].
#[unsafe(no_mangle)]
pub extern "C" fn perry_web_ffi_arguments() {
    register();
    FUNCTIONS.with(|functions| {
        let functions = &mut *functions.borrow_mut();
        let frame = functions.spare.pop().unwrap_or_default();
        functions.frames.push(frame);
    });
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
    FUNCTIONS.with(|functions| {
        let functions = &mut *functions.borrow_mut();
        if let Some(mut frame) = functions.frames.pop() {
            frame.clear();
            functions.spare.push(frame);
        }
    });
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
    if !JSValue::from_bits(value.to_bits()).is_pointer() || page_id(value).is_some() {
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
            crate::string::string_as_str(text).into_owned()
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
        functions.live.retire_all();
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
