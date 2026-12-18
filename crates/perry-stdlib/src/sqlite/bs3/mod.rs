//! The ordinary better-sqlite3 classes share a constructor per realm.
use super::{
    bigint_to_i64, bool_f64, column_metadata, column_text, expanded_sql_of, f64_from_jsvalue,
    finalize_and_close, null_f64, open_flags, sqlite_c_string_value, sqlite_errmsg_raw,
    string_value, throw_plain_type as type_error, undefined_f64 as undef, value_from_f64 as js,
};
use perry_runtime::{
    self as rt,
    closure::{self, ClosureHeader as FnObject, JsThis},
    gc::{RuntimeHandle as Root, RuntimeHandleScope as Scope},
    native_class_ids as ids,
    native_payload::{
        self as payload, owner, BirthProperty as Prop, NativePayloadFamily as Family,
        PayloadPrototype as Proto,
    },
    object, ArrayHeader, JSValue,
};
use rusqlite::ffi;
use std::{
    cell::Cell,
    ffi::{c_int, CStr},
    ptr,
    rc::Rc,
};

#[cfg(test)]
macro_rules! info {
 ($body:path,$n:tt)=>{rt::fn_info!($body,$n;with_declared($n),with_flags(closure::FN_STRICT))};
}
// Keep the owner's constant strings in individually discardable sections.
// Anonymous 4/8/16-byte literals otherwise join the same ELF constant pool
// as unrelated providers in the prebuilt stdlib archive.
macro_rules! owner_text {
    ($text:expr) => {{
        static BYTES: [u8; $text.len()] = *$text.as_bytes().first_chunk().unwrap();
        const {
            match std::str::from_utf8(&BYTES) {
                Ok(s) => s,
                Err(_) => unreachable!(),
            }
        }
    }};
}

mod bind;
mod database;
mod error;
mod statement;
#[cfg(test)]
mod tests;

fn key(name: &str) -> f64 {
    f64_from_jsvalue(string_value(name))
}
fn boxed<T>(p: *mut T) -> f64 {
    rt::js_nanbox_pointer(p as i64)
}
fn record(n: u32) -> f64 {
    boxed(rt::js_object_alloc(0, n))
}
fn get(o: f64, name: &str) -> f64 {
    let s = Scope::new();
    let o = s.root_nanbox_f64(o);
    let k = key(name);
    owner::get_key(o.get_nanbox_f64(), k)
}
fn call(f: f64, this: f64, args: &[f64]) -> f64 {
    unsafe { closure::call_value(f, JsThis::from_f64(this), args) }
}
fn construct(f: f64, args: &[f64]) -> f64 {
    unsafe { object::js_new_function_construct(f, args.as_ptr(), args.len()) }
}
fn capture(c: *const FnObject, n: u32) -> f64 {
    closure::js_closure_get_capture_f64(c, n)
}
fn define(obj: f64, k: f64, v: f64, writable: bool, enumerable: bool) {
    let s = Scope::new();
    let [obj, k, v] = [obj, k, v].map(|v| s.root_nanbox_f64(v));
    let d = s.root_nanbox_f64(record(4));
    owner::data(d.get_nanbox_f64(), "value", v.get_nanbox_f64(), true);
    owner::data(d.get_nanbox_f64(), "writable", bool_f64(writable), true);
    owner::data(d.get_nanbox_f64(), "enumerable", bool_f64(enumerable), true);
    owner::data(d.get_nanbox_f64(), "configurable", bool_f64(writable), true);
    object::js_object_define_property(obj.get_nanbox_f64(), k.get_nanbox_f64(), d.get_nanbox_f64());
}
// Keep diagnostic fragments with the reachable owner. Rust format strings
// share a mergeable section with unrelated stdlib code even after link GC.
#[cold]
#[inline(never)]
fn message(parts: &[&str]) -> String {
    parts.concat()
}

fn range(msg: &str) -> ! {
    let text = rt::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    rt::exception::throw_core(rt::error::CoreError::range_error(text))
}
fn nullish(v: f64) -> bool {
    js(v).is_null() || js(v).is_undefined()
}
fn buffer(v: f64) -> bool {
    rt::buffer::js_buffer_is_node_buffer(v.to_bits() as i64) != 0
}
fn array(v: f64) -> *const ArrayHeader {
    js(v).as_pointer::<ArrayHeader>()
}
fn length(v: f64) -> u32 {
    rt::js_array_length(array(v))
}
fn at(v: f64, i: u32) -> f64 {
    f64_from_jsvalue(rt::js_array_get(array(v), i))
}
fn push(a: &Root<'_>, value: f64) {
    let arr = array(a.get_nanbox_f64()).cast_mut();
    a.set_nanbox_f64(boxed(rt::js_array_push(arr, js(value))));
}
fn sql(v: f64) {
    if !js(v).is_any_string() {
        type_error("Expected first argument to be a string")
    }
}

#[cfg(feature = "sqlite-owner-bench")]
#[unsafe(export_name = "perry_fn_bs3__factory")]
pub extern "C" fn ps_bs3_test_constructor() -> f64 {
    database::constructor()
}

#[unsafe(no_mangle)]
pub extern "C" fn js_stdlib_install_bs3_owner() {
    let ctor = database::constructor();
    object::install_bs3_exports(ctor, database::error_class());
}
