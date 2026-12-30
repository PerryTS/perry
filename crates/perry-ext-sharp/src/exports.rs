//! `module.exports` of the package: the callable `sharp` with its members.
//!
//! A direct call `sharp(input)` is lowered to `js_sharp_from_input`. Every
//! other use (a dynamic import, a `require` result, a value passed around)
//! needs the function itself, which this module builds once per thread.

use std::sync::Once;
use std::sync::atomic::{AtomicU32, Ordering};

use perry_ffi::{
    ErrorKind, JsThis, JsValue, RawClosureHeader, StringHeader, TransientRootScope,
    TransientRootedNanbox, alloc_closure, alloc_object, alloc_string, copy_string_from_raw,
    js_function_info, object_field_by_name, throw_with_code,
};

use crate::{dispatch, js_sharp_from_input};

type Provider = unsafe extern "C" fn(*const u8, usize, *mut f64) -> i32;

unsafe extern "C" {
    fn js_register_package_exports(module: *const u8, len: usize, provider: Provider);
    fn js_put_value_set(target: f64, key: f64, value: f64, receiver: f64, strict: i32) -> f64;
    fn js_object_define_property(object: f64, key: f64, descriptor: f64) -> f64;
}

const PACKAGE: &str = "sharp";
const VERSION: &str = "0.35.3";

pub(crate) const GRAVITY: &[(&str, f64)] = &[
    ("center", 0.0),
    ("centre", 0.0),
    ("north", 1.0),
    ("east", 2.0),
    ("south", 3.0),
    ("west", 4.0),
    ("northeast", 5.0),
    ("southeast", 6.0),
    ("southwest", 7.0),
    ("northwest", 8.0),
];
pub(crate) const POSITION: &[(&str, f64)] = &[
    ("top", 1.0),
    ("right", 2.0),
    ("bottom", 3.0),
    ("left", 4.0),
    ("right top", 5.0),
    ("right bottom", 6.0),
    ("left bottom", 7.0),
    ("left top", 8.0),
];
pub(crate) const STRATEGY: &[(&str, f64)] = &[("entropy", 16.0), ("attention", 17.0)];
const KERNEL: &[&str] = &[
    "nearest", "linear", "cubic", "mitchell", "lanczos2", "lanczos3", "mks2013", "mks2021",
];
const FIT: &[&str] = &["contain", "cover", "fill", "inside", "outside"];

/// Called at start-up by a program that imports the package.
#[unsafe(no_mangle)]
pub extern "C" fn js_sharp_install_exports() {
    static INSTALL: Once = Once::new();
    INSTALL.call_once(|| {
        unsafe { js_register_package_exports(PACKAGE.as_ptr(), PACKAGE.len(), export) };
        dispatch::register();
    });
}

unsafe extern "C" fn export(name: *const u8, len: usize, out: *mut f64) -> i32 {
    let name = unsafe { std::slice::from_raw_parts(name, len) };
    if name != b"default" {
        return 0;
    }
    unsafe { *out = sharp_function() };
    1
}

pub(crate) fn abi(value: JsValue) -> f64 {
    f64::from_bits(value.bits())
}

pub(crate) fn text(text: &str) -> f64 {
    abi(JsValue::from_string_ptr(alloc_string(text).as_raw()))
}

pub(crate) fn set(target: &TransientRootedNanbox, name: &str, value: f64) {
    let scope = TransientRootScope::enter();
    let value = scope.root_nanbox(value);
    let key = text(name);
    let target = target.get();
    unsafe { js_put_value_set(target, key, value.get(), target, 1) };
}

pub(crate) fn object(fill: impl FnOnce(&TransientRootedNanbox)) -> f64 {
    let scope = TransientRootScope::enter();
    let object = scope.root_nanbox(abi(alloc_object()));
    fill(&object);
    object.get()
}

pub(crate) fn numbers(entries: &[(&str, f64)]) -> f64 {
    object(|o| {
        for (name, value) in entries {
            set(o, name, *value);
        }
    })
}

fn names(entries: &[&str]) -> f64 {
    object(|o| {
        for name in entries {
            set(o, name, text(name));
        }
    })
}

fn sharp_function() -> f64 {
    let scope = TransientRootScope::enter();
    let closure = |info| abi(JsValue::from_object_ptr(alloc_closure(info, 0)));
    let sharp = scope.root_nanbox(closure(js_function_info!(call_sharp, 1; with_length(2))));
    let key = scope.root_nanbox(text("name"));
    let name = object(|o| set(o, "value", text("Sharp")));
    unsafe { js_object_define_property(sharp.get(), key.get(), name) };
    set(&sharp, "gravity", numbers(GRAVITY));
    set(&sharp, "strategy", numbers(STRATEGY));
    set(&sharp, "kernel", names(KERNEL));
    set(&sharp, "fit", names(FIT));
    set(&sharp, "position", numbers(POSITION));
    set(&sharp, "cache", closure(js_function_info!(cache, 1)));
    set(
        &sharp,
        "concurrency",
        closure(js_function_info!(concurrency, 1)),
    );
    set(&sharp, "counters", closure(js_function_info!(counters, 0)));
    set(&sharp, "simd", closure(js_function_info!(simd, 1)));
    let version = object(|o| {
        let version = text(VERSION);
        set(o, "sharp", version);
    });
    set(&sharp, "versions", version);
    sharp.get()
}

extern "C" fn call_sharp(_: *const RawClosureHeader, _: JsThis, input: f64) -> f64 {
    let handle = unsafe { js_sharp_from_input(input.to_bits() as i64) };
    dispatch::instance(handle)
}

/// Perry keeps no operation cache, so nothing is ever in it. The limits are
/// what the program set, starting from the package's defaults.
static CACHE_MAX: [AtomicU32; 3] = [AtomicU32::new(50), AtomicU32::new(20), AtomicU32::new(100)];

extern "C" fn cache(_: *const RawClosureHeader, _: JsThis, options: f64) -> f64 {
    let options = JsValue::from_bits(options.to_bits());
    if options.is_bool() {
        let limits = if options.to_bool() {
            [50, 20, 100]
        } else {
            [0; 3]
        };
        for (slot, limit) in CACHE_MAX.iter().zip(limits) {
            slot.store(limit, Ordering::Relaxed);
        }
    } else if options.is_pointer() {
        let scope = TransientRootScope::enter();
        let options = scope.root_nanbox(abi(options));
        for (slot, name) in CACHE_MAX.iter().zip(["memory", "files", "items"]) {
            let value = object_field_by_name(JsValue::from_bits(options.get().to_bits()), name);
            if value.is_undefined() || value.is_null() {
                continue;
            }
            match integer(value).filter(|n| *n >= 0.0) {
                Some(limit) => slot.store(limit as u32, Ordering::Relaxed),
                None => {
                    let failure = invalid_parameter(name, "a positive integer", value);
                    // A throw runs no destructors.
                    drop(scope);
                    failure.throw()
                }
            }
        }
    }
    let [memory, files, items] = [0, 1, 2].map(|i| CACHE_MAX[i].load(Ordering::Relaxed) as f64);
    object(|o| {
        set(
            o,
            "memory",
            numbers(&[("current", 0.0), ("high", 0.0), ("max", memory)]),
        );
        set(o, "files", numbers(&[("current", 0.0), ("max", files)]));
        set(o, "items", numbers(&[("current", 0.0), ("max", items)]));
    })
}

/// Threads per image. An image is processed on one pool thread whatever the
/// program sets; the setting is kept so that it reads back.
static CONCURRENCY: AtomicU32 = AtomicU32::new(0);

extern "C" fn concurrency(_: *const RawClosureHeader, _: JsThis, threads: f64) -> f64 {
    if let Some(threads) = integer(JsValue::from_bits(threads.to_bits())) {
        CONCURRENCY.store(threads.clamp(0.0, 1024.0) as u32, Ordering::Relaxed);
    }
    match CONCURRENCY.load(Ordering::Relaxed) {
        0 => std::thread::available_parallelism().map_or(1.0, |n| n.get() as f64),
        threads => threads as f64,
    }
}

extern "C" fn counters(_: *const RawClosureHeader, _: JsThis) -> f64 {
    numbers(&[("queue", 0.0), ("process", 0.0)])
}

/// The resizer always uses the vector instructions the CPU has.
extern "C" fn simd(_: *const RawClosureHeader, _: JsThis, _enable: f64) -> f64 {
    abi(JsValue::from_bool(true))
}

pub(crate) fn integer(value: JsValue) -> Option<f64> {
    let number = value.is_number().then(|| value.to_number())?;
    (number.is_finite() && number.fract() == 0.0).then_some(number)
}

unsafe extern "C" {
    fn js_string_coerce(value: f64) -> *mut StringHeader;
    fn js_value_typeof(value: f64) -> *mut StringHeader;
}

/// The message of an `Error` that a call throws.
#[derive(Debug, PartialEq)]
pub(crate) struct Failure(pub(crate) String);

impl Failure {
    /// The caller holds no value with a destructor: a throw runs none.
    pub(crate) fn throw(self) -> ! {
        throw_with_code(&self.0, "", ErrorKind::Error)
    }
}

/// The package's `is.invalidParameterError`.
pub(crate) fn invalid_parameter(name: &str, expected: &str, actual: JsValue) -> Failure {
    let scope = TransientRootScope::enter();
    let actual = scope.root_nanbox(abi(actual));
    let text = unsafe { copy_string_from_raw(js_string_coerce(actual.get())) };
    let kind = unsafe { copy_string_from_raw(js_value_typeof(actual.get())) };
    Failure(format!(
        "Expected {expected} for {name} but received {text} of type {kind}"
    ))
}
