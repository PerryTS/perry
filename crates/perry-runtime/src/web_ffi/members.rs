//! Reads, calls and iteration of page objects ([`super::PAGE_OBJECT`]).
//!
//! A read the program's own objects do not answer (own properties the program set,
//! the page object's prototype, `Object.prototype`) asks the page, and so does `in`.
//! A page function can be called, with `this`, and constructed, and `typeof` says
//! `"function"` for it. `for...of`, spread and destructuring take the page's iterator.
//!
//! The runtime's dispatch points reach these through [`OPS`], which only
//! [`super::perry_web_ffi_page_new`] fills: a program that never receives a page object
//! links none of the `ffi_page` imports below.

use super::page_id;
use crate::closure::JsThis;
use crate::feature_hooks::Hook;
use crate::gc::RuntimeHandleScope;
use crate::object::prototype_chain::ResolutionMarker;
use crate::value::{js_nanbox_pointer, js_nanbox_string, JSValue};
use crate::{ObjectHeader, StringHeader};

// `perry-host.js` documents each reply. A page error is thrown into the program.
#[cfg(not(test))]
#[link(wasm_import_module = "ffi_page")]
unsafe extern "C" {
    fn perry_page_get(page: u32, key: u64) -> u64;
    fn perry_page_has(page: u32, key: u64) -> i32;
    fn perry_page_call(page: u32, this: u64, args: u64, construct: i32) -> u64;
    fn perry_page_iterator(page: u32) -> u64;
    fn perry_page_kind(page: u32) -> i32;
}
#[cfg(test)]
use super::tests::page::{
    perry_page_call, perry_page_get, perry_page_has, perry_page_iterator, perry_page_kind,
};

/// The operations, behind one pointer that only a page link fills, so a program
/// without page objects links none of them.
pub(super) struct PageOps {
    read_value: fn(f64, f64) -> Option<f64>,
    has: fn(f64, f64) -> Option<f64>,
    is_function: fn(f64) -> bool,
    is_constructor: fn(f64) -> Option<bool>,
    call_page: unsafe fn(f64, f64, *const f64, usize, bool) -> Option<f64>,
    call_method: unsafe fn(f64, &[u8], *const f64, usize) -> Option<f64>,
    iterator: fn(f64) -> Option<f64>,
}

pub(super) static OPS: Hook<&'static PageOps> = Hook::empty();

pub(super) static PAGE_OPS: PageOps = PageOps {
    read_value: page_read,
    has: page_has,
    is_function: |value| page_id(value).is_some_and(|page| unsafe { perry_page_kind(page) != 0 }),
    is_constructor: |value| Some(unsafe { perry_page_kind(page_id(value)?) } == 2),
    call_page: page_call,
    call_method: page_call_method,
    iterator: page_iterator,
};

/// `obj[key]` of a page object: the program's answer, else the page's.
#[inline(always)]
pub(crate) fn read(obj: *const ObjectHeader, key: *const StringHeader) -> Option<JSValue> {
    let ops = OPS.peek()?;
    if key.is_null() || obj as u64 & !crate::value::POINTER_MASK != 0 {
        return None;
    }
    let value = (ops.read_value)(js_nanbox_pointer(obj as i64), js_nanbox_string(key as i64))?;
    Some(JSValue::from_bits(value.to_bits()))
}

/// [`read`] of any key but a symbol, which only the program's objects answer.
#[inline(always)]
pub(crate) fn read_value(obj: f64, key: f64) -> Option<f64> {
    (OPS.peek()?.read_value)(obj, key)
}

/// `key in obj` of a page object: the program's answer, else the page's.
#[inline(always)]
pub(crate) fn has(obj: f64, key: f64) -> Option<f64> {
    (OPS.peek()?.has)(obj, key)
}

/// A page function: `typeof` says `"function"` and it can be called.
#[inline(always)]
pub(crate) fn is_function(value: f64) -> bool {
    OPS.peek().is_some_and(|ops| (ops.is_function)(value))
}

/// Whether the page function `value` can be constructed; `None` for any other value.
#[inline(always)]
pub(crate) fn is_constructor(value: f64) -> Option<bool> {
    (OPS.peek()?.is_constructor)(value)
}

/// Calls the page function `callee`, or constructs it.
///
/// # Safety
/// `args` must hold `count` live words.
#[inline(always)]
pub(crate) unsafe fn call_page(
    callee: f64,
    this: f64,
    args: *const f64,
    count: usize,
    construct: bool,
) -> Option<f64> {
    (OPS.peek()?.call_page)(callee, this, args, count, construct)
}

/// `obj.name(...args)` of a page object: `None` when the method is no function, so
/// the caller throws as for any other receiver.
///
/// # Safety
/// `args` must hold `count` live words.
#[inline(always)]
pub(crate) unsafe fn call_method(
    obj: f64,
    name: &[u8],
    args: *const f64,
    count: usize,
) -> Option<f64> {
    (OPS.peek()?.call_method)(obj, name, args, count)
}

/// The page's iterator of a page object.
#[inline(always)]
pub(crate) fn iterator(value: f64) -> Option<f64> {
    (OPS.peek()?.iterator)(value)
}

/// Runs `lookup` as if `page` were an ordinary object of the program.
#[inline(always)]
fn program_side<R>(page: u32, lookup: impl FnOnce() -> R) -> R {
    let _side = ResolutionMarker::enter(side_marker(page));
    lookup()
}

fn is_program_side(page: u32) -> bool {
    ResolutionMarker::is_held(side_marker(page))
}

/// The page's id as a number: a word no owner of a prototype resolution is.
fn side_marker(page: u32) -> u64 {
    f64::from(page).to_bits()
}

/// The key both sides are asked by, converted once; a symbol is the program's alone.
fn page_key(key: f64) -> Option<f64> {
    let key = if JSValue::from_bits(key.to_bits()).is_pointer() {
        unsafe { crate::object::js_to_property_key(key) }
    } else {
        key
    };
    // SAFETY: `key` is a value of the running program.
    (unsafe { crate::symbol::js_is_symbol(key) } == 0).then_some(key)
}

fn page_read(obj: f64, key: f64) -> Option<f64> {
    let id = page_id(obj)?;
    if is_program_side(id) {
        return None;
    }
    let scope = RuntimeHandleScope::new();
    let obj = scope.root_nanbox_f64(obj);
    let key = scope.root_nanbox_f64(page_key(key)?);
    // A property the program has answers, even when it holds `undefined`.
    let own = program_side(id, || {
        crate::object::js_in_operator(obj.get_nanbox_f64(), key.get_nanbox_f64())
    });
    if own.to_bits() == crate::value::TAG_TRUE {
        return Some(program_side(id, || {
            crate::value::js_dyn_index_get(obj.get_nanbox_f64(), key.get_nanbox_f64())
        }));
    }
    Some(f64::from_bits(unsafe {
        perry_page_get(id, key.get_nanbox_u64())
    }))
}

fn page_has(obj: f64, key: f64) -> Option<f64> {
    let id = page_id(obj)?;
    if is_program_side(id) {
        return None;
    }
    let scope = RuntimeHandleScope::new();
    let obj = scope.root_nanbox_f64(obj);
    let key = scope.root_nanbox_f64(page_key(key)?);
    let own = program_side(id, || {
        crate::object::js_in_operator(obj.get_nanbox_f64(), key.get_nanbox_f64())
    });
    let present = own.to_bits() == crate::value::TAG_TRUE
        || unsafe { perry_page_has(id, key.get_nanbox_u64()) != 0 };
    Some(f64::from_bits(JSValue::bool(present).bits()))
}

/// The page's iterator, unless the program gave the object its own `@@iterator`.
fn page_iterator(value: f64) -> Option<f64> {
    let id = page_id(value)?;
    let symbol = crate::symbol::well_known_symbol("iterator");
    if !symbol.is_null() {
        let symbol = f64::from_bits(JSValue::pointer(symbol as *const u8).bits());
        if crate::object::js_in_operator(value, symbol).to_bits() == crate::value::TAG_TRUE {
            return None;
        }
    }
    Some(f64::from_bits(unsafe { perry_page_iterator(id) }))
}

/// Passes the arguments to the page as one array of the program's, which the host
/// reads before it allocates anything.
unsafe fn page_call(
    callee: f64,
    this: f64,
    args: *const f64,
    count: usize,
    construct: bool,
) -> Option<f64> {
    let id = page_id(callee)?;
    let scope = RuntimeHandleScope::new();
    let this = scope.root_nanbox_f64(this);
    let words = if count == 0 {
        &[][..]
    } else {
        std::slice::from_raw_parts(args, count)
    };
    let array = scope.root_nanbox_f64(crate::closure::build_rest_array(words, false));
    let bits = perry_page_call(
        id,
        this.get_nanbox_u64(),
        array.get_nanbox_u64(),
        construct as i32,
    );
    Some(f64::from_bits(bits))
}

unsafe fn page_call_method(obj: f64, name: &[u8], args: *const f64, count: usize) -> Option<f64> {
    page_id(obj)?;
    let scope = RuntimeHandleScope::new();
    let obj = scope.root_nanbox_f64(obj);
    let words = if count == 0 {
        &[][..]
    } else {
        std::slice::from_raw_parts(args, count)
    };
    let words = scope.root_nanbox_f64_slice(words);
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    let method = page_read(obj.get_nanbox_f64(), js_nanbox_string(key as i64))?;
    if !crate::object::property_ops::is_callable_function(method) {
        return None;
    }
    let words = RuntimeHandleScope::refreshed_nanbox_f64_slice(&words);
    Some(crate::closure::native_call_value_this(
        method,
        JsThis::from_f64(obj.get_nanbox_f64()),
        words.as_ptr(),
        words.len(),
    ))
}
