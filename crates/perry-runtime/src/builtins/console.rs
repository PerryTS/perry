//! `console.*` runtime entry points.
//!
//! Split out of the original monolithic `builtins.rs` (#topic: split-large-files).
//! Covers every `js_console_*` FFI symbol — log/error/warn variants,
//! group/groupEnd, assert, trace, clear, dir, count, time/timeEnd/timeLog —
//! along with the lazy `console.log`-as-closure singleton and the shared
//! `console.group` indent prefix helper.

#[cfg(feature = "ohos-napi")]
use super::println;
use super::*;
use crate::object_value_doors::object_door;

/// Print a value to stdout (console.log implementation)
#[unsafe(no_mangle)]
pub extern "C" fn js_console_log(value: JSValue) {
    if value.is_undefined() {
        println!("undefined");
    } else if value.is_null() {
        println!("null");
    } else if value.is_bool() {
        println!("{}", value.as_bool());
    } else if value.is_number() {
        let n = value.as_number();
        // Match Node/V8 console.log semantics: distinguish -0 from 0
        if is_negative_zero(n) {
            println!("-0");
        } else if n.fract() == 0.0 && n.abs() < INT_EXACT_FASTPATH_LIMIT {
            // Print integers without decimal point
            println!("{}", n as i64);
        } else {
            println!("{}", format_finite_number_js(n));
        }
    } else if is_array_hole(f64::from_bits(value.bits())) {
        println!("undefined");
    } else {
        println!("{:?}", value);
    }
}

/// Print a dynamic value to stdout (for union types, etc.)
/// Takes an f64 that uses proper NaN-boxing to distinguish types.
/// - Numbers are stored as regular f64 values
/// - Strings are stored as NaN-boxed pointers (tag 0x7FFF)
/// - Objects are stored as NaN-boxed pointers (tag 0x7FFD)
#[unsafe(no_mangle)]
pub extern "C" fn js_console_log_dynamic(value: f64) {
    let value = key_as_text(value);
    let jsval = JSValue::from_bits(value.to_bits());
    let p = console_group_prefix();

    if jsval.is_undefined() {
        println!("{}undefined", p);
    } else if jsval.is_null() {
        println!("{}null", p);
    } else if jsval.is_bool() {
        println!("{}{}", p, jsval.as_bool());
    } else if jsval.is_any_string() {
        // Heap STRING_TAG or inline SHORT_STRING_TAG (SSO).
        match jsvalue_string_content(value) {
            Some(s) => println!("{}{}", p, s),
            None => println!("{}null", p),
        }
    } else if jsval.is_reference() {
        // Object/array pointer or native handle (#12540) - format as JSON
        println!("{}{}", p, format_jsvalue(value, 0));
    } else if jsval.is_bigint() {
        // Bigint — defer to format_jsvalue which already prints the
        // "<digits>n" form. Without this, the fall-through below
        // treats the NaN-tagged bits as a raw double and prints
        // `NaN` for every single-arg `console.log(x)` where x is a
        // bigint (refs GH #33).
        println!("{}{}", p, format_jsvalue(value, 0));
    } else if is_array_hole(value) {
        println!("{}undefined", p);
    } else {
        // Must be a regular number — but first check for a raw (non-NaN-boxed)
        // heap pointer. The codegen returns Buffer pointers as
        // raw `i64` bitcast to `f64` (no POINTER_TAG), so `is_pointer()` is
        // false yet the bit pattern is a valid buffer address. Detect by
        // looking up the raw bits in the thread-local BUFFER_REGISTRY.
        let raw_bits = value.to_bits();
        if raw_bits > 0x1000
            && (raw_bits >> 48) == 0
            // #10694: allocator-owned before the brand probes read the header.
            && crate::buffer::header_is_owned(raw_bits as usize)
            && (crate::typedarray_hook_slots::lookup_typed_array_kind(raw_bits as usize).is_some()
                || crate::buffer::is_registered_buffer(raw_bits as usize))
        {
            println!("{}{}", p, format_jsvalue(value, 0));
            return;
        }
        let n = value;
        if n.is_nan() {
            println!("{}NaN", p);
        } else if n.is_infinite() {
            if n > 0.0 {
                println!("{}Infinity", p);
            } else {
                println!("{}-Infinity", p);
            }
        } else if is_negative_zero(n) {
            println!("{}-0", p);
        } else if n.fract() == 0.0 && n.abs() < INT_EXACT_FASTPATH_LIMIT {
            println!("{}{}", p, n as i64);
        } else {
            // Match `js_console_error_dynamic` / `js_console_warn_dynamic`: use the
            // shared JS formatter (shortest round-trip + the 1e21/1e-6 exponential
            // thresholds), not Rust's `f64` Display — which prints `1e21` as
            // `1000000000000000000000` instead of Node's `1e+21` (#6127).
            println!("{}{}", p, format_finite_number_js(n));
        }
    }
}

/// Thunk for `console.log` exposed as a real callable closure value
/// (#236). Lets `Promise.resolve(x).then(console.log)` actually call into
/// `js_console_log_dynamic` instead of being a no-op sentinel; it is a JS
/// body (`perry_abi::JS_BODY_*`: callee, receiver, one argument).
extern "C" fn console_log_callable_thunk(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    value: f64,
) -> f64 {
    js_console_log_dynamic(value);
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

use std::sync::atomic::{AtomicI64, Ordering};
per_test_global! {
    /// Singleton closure pointer for `console.log` exposed as a value.
    /// Allocated lazily by `js_console_log_as_closure`. Kept alive across GC
    /// cycles by the `scan_console_log_singleton_roots` scanner registered in
    /// `gc::gc_init`.
    static CONSOLE_LOG_SINGLETON: AtomicI64 = AtomicI64::new(0);
}

/// Returns a singleton ClosureHeader pointer that, when invoked through
/// `js_closure_call1`, calls `console.log` on the argument. Used by codegen
/// for the `let f = console.log` / `.then(console.log)` shapes — pre-fix
/// (#236) those lowered to the sentinel `0.0` ClosurePtr and the chained
/// promise either hung (when `.then` was the consumer) or silently dropped
/// the value. Lazily allocated on first use; the closure carries no
/// captures so it's a single 16-byte allocation per process.
#[unsafe(no_mangle)]
pub extern "C" fn js_console_log_as_closure() -> f64 {
    let cached = CONSOLE_LOG_SINGLETON.load(Ordering::Acquire);
    let closure_ptr = if cached != 0 {
        cached as *mut crate::closure::ClosureHeader
    } else {
        // #11471: the hook must exist before the slot can hold an address.
        static REGISTER_THREAD_EXIT_HOOK: std::sync::Once = std::sync::Once::new();
        REGISTER_THREAD_EXIT_HOOK.call_once(|| {
            crate::arena::thread_exit::register_thread_exit_range_hook(
                release_console_log_singleton_in_freed_ranges,
            );
        });
        let fresh =
            crate::closure::js_closure_alloc(crate::fn_info!(console_log_callable_thunk, 1), 0);
        // CAS so concurrent first-use callers don't leak a closure.
        // The loser's allocation is unreachable by any user code path
        // and will be reclaimed by the next GC sweep. The winner is
        // stored in the root slot through the root barrier path.
        match crate::gc::runtime_compare_exchange_root_atomic_raw_i64(
            &CONSOLE_LOG_SINGLETON,
            0,
            fresh as i64,
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => fresh,
            Err(winner) => winner as *mut crate::closure::ClosureHeader,
        }
    };
    f64::from_bits(JSValue::pointer(closure_ptr as *const u8).bits())
}

/// #11471: the singleton is allocated in the arena of whichever thread first
/// reads `console.log` as a value, but cached process-wide. When that thread
/// exits, clear the slot (only if it still holds that thread's closure), so
/// the next reader allocates a fresh one on its own heap instead of being
/// handed a freed (or reused) address. Registered from the allocation path
/// rather than called from `release_freed_ranges`, because this module is
/// private to `builtins`.
fn release_console_log_singleton_in_freed_ranges(freed: &crate::arena::thread_exit::FreedRanges) {
    let cached = CONSOLE_LOG_SINGLETON.load(Ordering::Acquire);
    if cached != 0 && freed.holds_i64(cached) {
        let _ =
            CONSOLE_LOG_SINGLETON.compare_exchange(cached, 0, Ordering::AcqRel, Ordering::Acquire);
    }
}

/// `console[dynamicKey]` — resolve a console method by a RUNTIME key string,
/// returning the same bound native closure a static `console.<key>` value read
/// produces. Codegen routes the computed-member form here (`console[m](...)`,
/// `const f = console[m]`, `loadEnvConfig(dir, true, console, false)` reaching
/// into a forwarded console). Without it the receiver collapsed to the
/// `GlobalGet(0)` sentinel and the method was read off numeric `0`, so the call
/// threw `(number).log is not a function` (the Next.js `_log.event` wall:
/// `prefixedLog` does `console[consoleMethod](...)`). A non-string key or an
/// unknown method name yields `undefined`, matching a real object miss.
#[unsafe(no_mangle)]
pub extern "C" fn js_console_method_by_value(key: f64) -> f64 {
    // Apply JS property-key coercion before the lookup: `console[0]` → "0",
    // `console[{toString:()=>'log'}]` → "log". A Symbol key coerces to a
    // symbol (not a string method name), so it falls through to `undefined`,
    // matching a real object miss.
    let coerced = unsafe { crate::object::js_to_property_key(key) };
    let name = match jsvalue_string_content(coerced) {
        Some(s) => s,
        None => return f64::from_bits(crate::value::TAG_UNDEFINED),
    };
    unsafe {
        crate::object::js_native_module_property_by_name(
            b"console".as_ptr(),
            "console".len(),
            name.as_ptr(),
            name.len(),
        )
    }
}

/// GC root scanner: pin the lazily-allocated `console.log`-as-closure
/// singleton against the next sweep.
pub fn scan_console_log_singleton_roots(mark: &mut dyn FnMut(f64)) {
    let mut visitor = crate::gc::RuntimeRootVisitor::for_copy(mark);
    scan_console_log_singleton_roots_mut(&mut visitor);
}

pub fn scan_console_log_singleton_roots_mut(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    visitor.visit_atomic_i64_slot(&CONSOLE_LOG_SINGLETON, Ordering::Acquire, Ordering::Release);
}

/// Print a number to stdout (optimized path for known numbers)
#[unsafe(no_mangle)]
pub extern "C" fn js_console_log_number(value: f64) {
    if is_negative_zero(value) {
        println!("-0");
    } else if value.is_nan() {
        println!("NaN");
    } else if value.is_infinite() {
        if value > 0.0 {
            println!("Infinity");
        } else {
            println!("-Infinity");
        }
    } else if value.fract() == 0.0 && value.abs() < INT_EXACT_FASTPATH_LIMIT {
        println!("{}", value as i64);
    } else {
        println!("{}", format_finite_number_js(value));
    }
}

/// Print an i32 to stderr (console.error)
#[unsafe(no_mangle)]
pub extern "C" fn js_console_error_i32(value: i32) {
    eprintln!("{}", value);
}

/// Print a dynamic value to stderr (console.error for union types)
#[unsafe(no_mangle)]
pub extern "C" fn js_console_error_dynamic(value: f64) {
    let value = key_as_text(value);
    let jsval = JSValue::from_bits(value.to_bits());

    if jsval.is_undefined() {
        eprintln!("undefined");
    } else if jsval.is_null() {
        eprintln!("null");
    } else if jsval.is_bool() {
        eprintln!("{}", jsval.as_bool());
    } else if jsval.is_any_string() {
        match jsvalue_string_content(value) {
            Some(s) => eprintln!("{}", s),
            None => eprintln!("null"),
        }
    } else if jsval.is_reference() {
        // Object/array pointer or native handle (#12540) - format as JSON
        eprintln!("{}", format_jsvalue(value, 0));
    } else if is_array_hole(value) {
        eprintln!("undefined");
    } else {
        let n = value;
        if n.is_nan() {
            eprintln!("NaN");
        } else if n.is_infinite() {
            if n > 0.0 {
                eprintln!("Infinity");
            } else {
                eprintln!("-Infinity");
            }
        } else if is_negative_zero(n) {
            eprintln!("-0");
        } else if n.fract() == 0.0 && n.abs() < INT_EXACT_FASTPATH_LIMIT {
            eprintln!("{}", n as i64);
        } else {
            eprintln!("{}", format_finite_number_js(n));
        }
    }
}

/// Print a number to stderr (console.error for numbers)
#[unsafe(no_mangle)]
pub extern "C" fn js_console_error_number(value: f64) {
    if is_negative_zero(value) {
        eprintln!("-0");
    } else if value.fract() == 0.0 && value.abs() < INT_EXACT_FASTPATH_LIMIT {
        eprintln!("{}", value as i64);
    } else {
        eprintln!("{}", format_finite_number_js(value));
    }
}

/// Print an i32 to stderr (console.warn)
#[unsafe(no_mangle)]
pub extern "C" fn js_console_warn_i32(value: i32) {
    eprintln!("{}", value);
}

/// Print a dynamic value to stderr (console.warn for union types)
#[unsafe(no_mangle)]
pub extern "C" fn js_console_warn_dynamic(value: f64) {
    let value = key_as_text(value);
    let jsval = JSValue::from_bits(value.to_bits());

    if jsval.is_undefined() {
        eprintln!("undefined");
    } else if jsval.is_null() {
        eprintln!("null");
    } else if jsval.is_bool() {
        eprintln!("{}", jsval.as_bool());
    } else if jsval.is_any_string() {
        match jsvalue_string_content(value) {
            Some(s) => eprintln!("{}", s),
            None => eprintln!("null"),
        }
    } else if jsval.is_reference() {
        // Object/array pointer or native handle (#12540) - format as JSON
        eprintln!("{}", format_jsvalue(value, 0));
    } else if is_array_hole(value) {
        eprintln!("undefined");
    } else {
        let n = value;
        if n.is_nan() {
            eprintln!("NaN");
        } else if n.is_infinite() {
            if n > 0.0 {
                eprintln!("Infinity");
            } else {
                eprintln!("-Infinity");
            }
        } else if is_negative_zero(n) {
            eprintln!("-0");
        } else if n.fract() == 0.0 && n.abs() < INT_EXACT_FASTPATH_LIMIT {
            eprintln!("{}", n as i64);
        } else {
            eprintln!("{}", format_finite_number_js(n));
        }
    }
}

/// Print a number to stderr (console.warn for numbers)
#[unsafe(no_mangle)]
pub extern "C" fn js_console_warn_number(value: f64) {
    if is_negative_zero(value) {
        eprintln!("-0");
    } else if value.fract() == 0.0 && value.abs() < INT_EXACT_FASTPATH_LIMIT {
        eprintln!("{}", value as i64);
    } else {
        eprintln!("{}", format_finite_number_js(value));
    }
}

/// Print an i32 to stdout
#[unsafe(no_mangle)]
pub extern "C" fn js_console_log_i32(value: i32) {
    println!("{}", value);
}

/// Print an i64 to stdout
#[unsafe(no_mangle)]
pub extern "C" fn js_console_log_i64(value: i64) {
    println!("{}", value);
}

// R-HELD F1: it publishes its argument array to the `console.log`
// diagnostics channel before formatting (node's console integration): the
// subscribers get that array and may change what it holds. Node makes and
// publishes it only when the channel has a subscriber (`hasSubscribers`).
crate::realm_decl! { "console.log", effects = { util_format(rest(0)); bind(pool("node:diagnostics_channel:subscribers")); when(local(0), callable, { calls(pool("node:diagnostics_channel:subscribers"), this = prim(undefined), args = [fresh(Array.prototype, elems = [rest(0)]), prim(str)]) }); returns(prim(undefined)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_console_log_spread(arr_ptr: *const crate::array::ArrayHeader) {
    print_console("log", arr_ptr, false);
}

// R-HELD F1: it publishes its argument array to the `console.info`
// diagnostics channel before formatting (node's console integration): the
// subscribers get that array and may change what it holds. Node makes and
// publishes it only when the channel has a subscriber (`hasSubscribers`).
crate::realm_decl! { "console.info", effects = { util_format(rest(0)); bind(pool("node:diagnostics_channel:subscribers")); when(local(0), callable, { calls(pool("node:diagnostics_channel:subscribers"), this = prim(undefined), args = [fresh(Array.prototype, elems = [rest(0)]), prim(str)]) }); returns(prim(undefined)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_console_info_spread(arr_ptr: *const crate::array::ArrayHeader) {
    print_console("info", arr_ptr, false);
}

// R-HELD F1: it publishes its argument array to the `console.debug`
// diagnostics channel before formatting (node's console integration): the
// subscribers get that array and may change what it holds. Node makes and
// publishes it only when the channel has a subscriber (`hasSubscribers`).
crate::realm_decl! { "console.debug", effects = { util_format(rest(0)); bind(pool("node:diagnostics_channel:subscribers")); when(local(0), callable, { calls(pool("node:diagnostics_channel:subscribers"), this = prim(undefined), args = [fresh(Array.prototype, elems = [rest(0)]), prim(str)]) }); returns(prim(undefined)) } }
#[unsafe(no_mangle)]
pub extern "C" fn js_console_debug_spread(arr_ptr: *const crate::array::ArrayHeader) {
    print_console("debug", arr_ptr, false);
}

// R-HELD F1: it publishes its argument array to the `console.error`
// diagnostics channel before formatting (node's console integration): the
// subscribers get that array and may change what it holds. Node makes and
// publishes it only when the channel has a subscriber (`hasSubscribers`).
crate::realm_decl! { "console.error", effects = { util_format(rest(0)); bind(pool("node:diagnostics_channel:subscribers")); when(local(0), callable, { calls(pool("node:diagnostics_channel:subscribers"), this = prim(undefined), args = [fresh(Array.prototype, elems = [rest(0)]), prim(str)]) }); returns(prim(undefined)) } }
/// Print multiple values to stderr (console.error with spread support)
#[unsafe(no_mangle)]
pub extern "C" fn js_console_error_spread(arr_ptr: *const crate::array::ArrayHeader) {
    print_console("error", arr_ptr, true);
}

// R-HELD F1: it publishes its argument array to the `console.warn`
// diagnostics channel before formatting (node's console integration): the
// subscribers get that array and may change what it holds. Node makes and
// publishes it only when the channel has a subscriber (`hasSubscribers`).
crate::realm_decl! { "console.warn", effects = { util_format(rest(0)); bind(pool("node:diagnostics_channel:subscribers")); when(local(0), callable, { calls(pool("node:diagnostics_channel:subscribers"), this = prim(undefined), args = [fresh(Array.prototype, elems = [rest(0)]), prim(str)]) }); returns(prim(undefined)) } }
/// Print multiple values to stderr (console.warn with spread support)
#[unsafe(no_mangle)]
pub extern "C" fn js_console_warn_spread(arr_ptr: *const crate::array::ArrayHeader) {
    // console.warn is essentially the same as console.error in Node.js
    print_console("warn", arr_ptr, true);
}

// R-HELD F1: it publishes its argument array to the `console.log`
// diagnostics channel before formatting (node's console integration): the
// subscribers get that array and may change what it holds. Node makes and
// publishes it only when the channel has a subscriber (`hasSubscribers`).
crate::realm_decl! { "console.dirxml", effects = { util_format(rest(0)); bind(pool("node:diagnostics_channel:subscribers")); when(local(0), callable, { calls(pool("node:diagnostics_channel:subscribers"), this = prim(undefined), args = [fresh(Array.prototype, elems = [rest(0)]), prim(str)]) }); returns(prim(undefined)) } }
/// `console.dirxml(...data)`: node's `this.log(...data)`.
pub fn js_console_dirxml_spread(arr_ptr: *const crate::array::ArrayHeader) {
    js_console_log_spread(arr_ptr)
}

/// Print one console call's arguments to its stream: a blank line for a null
/// array, which is a call without arguments.
fn print_console(channel: &str, args: *const crate::array::ArrayHeader, stderr: bool) {
    if let Some(print) = object_door!(CONSOLE_PRINT, print_with_object_support) {
        return print(channel, args, stderr);
    }
    if args.is_null() {
        return write_plain_line("", stderr);
    }
    // SAFETY: a live argument array; the formatting allocates no heap value.
    let args = unsafe {
        std::slice::from_raw_parts(
            crate::array::array_elements_ptr(args) as *const f64,
            (*args).length as usize,
        )
    };
    let text = super::formatting::format_primitives(args);
    write_plain_line(&text, stderr);
}

/// A line written to the stream itself: without objects the program has
/// replaced neither stream's `write` and opened no console group.
fn write_plain_line(text: &str, stderr: bool) {
    use std::io::Write;
    if stderr {
        let _ = writeln!(crate::agent_state::stdio::stderr().lock(), "{text}");
    } else {
        let _ = writeln!(crate::agent_state::stdio::stdout().lock(), "{text}");
    }
}

/// [`print_console`] for arguments of any type.
pub(crate) fn print_with_object_support(
    channel: &str,
    args: *const crate::array::ArrayHeader,
    stderr: bool,
) {
    if args.is_null() {
        return print_console_text("", stderr);
    }
    crate::node_submodules::diagnostics_channel_publish_console(channel, args);
    print_console_formatted(args, stderr);
}

fn print_console_formatted(arr_ptr: *const crate::array::ArrayHeader, stderr: bool) {
    let formatted = js_util_format(arr_ptr);
    let text = jsvalue_string_content(formatted).unwrap_or_default();
    print_console_text(&text, stderr);
    crate::node_submodules::diagnostics_channel_drain_uncaught();
}

fn print_console_text(text: &str, stderr: bool) {
    let prefix = console_group_prefix();
    let mut out = String::new();
    if prefix.is_empty() {
        out.push_str(text);
    } else {
        for (i, line) in text.split('\n').enumerate() {
            if i > 0 {
                out.push('\n');
            }
            out.push_str(&prefix);
            out.push_str(line);
        }
    }
    if stderr {
        eprintln!("{}", out);
    } else {
        println!("{}", out);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_console_noop() {}

fn console_undefined() -> f64 {
    f64::from_bits(JSValue::undefined().bits())
}

fn throw_plain_console_error(message: &str) -> ! {
    let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::error(msg))
}

fn throw_console_symbol_to_string_type_error() -> ! {
    let message = b"Cannot convert a Symbol value to a string";
    let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg))
}

fn console_is_callable(value: f64) -> bool {
    let ptr = crate::value::js_nanbox_get_pointer(value) as usize;
    ptr >= 0x1000 && crate::closure::is_closure_ptr(ptr)
}

unsafe fn console_string_len(value: f64) -> Option<usize> {
    let jsval = JSValue::from_bits(value.to_bits());
    if !jsval.is_any_string() {
        return None;
    }
    let ptr = crate::value::js_jsvalue_to_string(value) as *const StringHeader;
    if ptr.is_null() {
        return None;
    }
    Some((*ptr).byte_len as usize)
}

fn console_make_named_function(
    scope: &crate::gc::RuntimeHandleScope,
    name: &str,
    info: *const crate::closure::JsFunctionInfo,
    exposed_length: u32,
) -> f64 {
    let closure = crate::closure::js_closure_alloc(info, 0);
    let closure_handle = scope.root_raw_mut_ptr(closure);
    closure_handle.with_mut_ptr::<crate::closure::ClosureHeader, _>(|closure| {
        crate::object::set_bound_native_closure_name(closure, name)
    });
    closure_handle.with_mut_ptr::<crate::closure::ClosureHeader, _>(|closure| {
        crate::object::set_builtin_closure_length(closure as usize, exposed_length)
    });
    closure_handle.with_mut_ptr::<crate::closure::ClosureHeader, _>(|closure| {
        crate::value::js_nanbox_pointer(closure as i64)
    })
}

/// The key is allocated before `obj` and `value` are read, so neither copy
/// can name an object the allocation moved.
fn console_set_field(
    obj: &crate::gc::RuntimeHandle<'_>,
    name: &str,
    value: &crate::gc::RuntimeHandle<'_>,
) {
    let key = js_string_from_bytes(name.as_ptr(), name.len() as u32);
    obj.with_mut_ptr::<crate::object::ObjectHeader, _>(|obj| {
        crate::object::js_object_set_field_by_name(obj, key, value.get_nanbox_f64())
    });
}

extern "C" fn console_context_method_noop(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
) -> f64 {
    console_undefined()
}

extern "C" fn console_task_run(
    _closure: *const crate::closure::ClosureHeader,
    _this: crate::closure::JsThis,
    callback: f64,
) -> f64 {
    if !console_is_callable(callback) {
        throw_plain_console_error("First argument must be a function.");
    }
    unsafe {
        crate::closure::js_native_call_value(
            callback,
            crate::closure::plain_call_receiver(),
            std::ptr::null(),
            0,
        )
    }
}

/// `console.context([name])` returns an inspector-scoped console object in
/// Node. Perry has no inspector context plumbing here, but the object shape is
/// observable by feature detection.
#[unsafe(no_mangle)]
pub extern "C" fn js_console_context(name: f64) -> f64 {
    let jsval = JSValue::from_bits(name.to_bits());
    if !jsval.is_undefined() {
        if unsafe { crate::symbol::js_is_symbol(name) != 0 } {
            throw_console_symbol_to_string_type_error();
        }
        let _ = crate::value::js_jsvalue_to_string(name);
    }

    let scope = crate::gc::RuntimeHandleScope::new();
    let obj = crate::object::js_object_alloc(0, 0);
    let obj_handle = scope.root_raw_mut_ptr(obj);
    for method in [
        "assert",
        "clear",
        "count",
        "countReset",
        "debug",
        "dir",
        "dirXml",
        "error",
        "group",
        "groupCollapsed",
        "groupEnd",
        "info",
        "log",
        "profile",
        "profileEnd",
        "table",
        "time",
        "timeEnd",
        "timeLog",
        "timeStamp",
        "trace",
        "warn",
    ] {
        let func = console_make_named_function(
            &scope,
            method,
            crate::fn_info!(console_context_method_noop, 0; with_declared(0)),
            1,
        );
        let func_handle = scope.root_nanbox_f64(func);
        console_set_field(&obj_handle, method, &func_handle);
    }

    obj_handle.with_mut_ptr::<crate::object::ObjectHeader, _>(|obj| {
        crate::value::js_nanbox_pointer(obj as i64)
    })
}

/// `console.createTask(name)` is V8 inspector async-stack tagging. The
/// compatibility surface returns `{ run(fn) }`; `run` executes and forwards
/// the callback result while preserving thrown errors.
#[unsafe(no_mangle)]
pub extern "C" fn js_console_create_task(name: f64) -> f64 {
    let len = unsafe { console_string_len(name) };
    if len.unwrap_or(0) == 0 {
        throw_plain_console_error("First argument must be a non-empty string.");
    }

    let scope = crate::gc::RuntimeHandleScope::new();
    let obj = crate::object::js_object_alloc(0, 0);
    let obj_handle = scope.root_raw_mut_ptr(obj);
    let run = console_make_named_function(
        &scope,
        "run",
        crate::fn_info!(console_task_run, 1; with_declared(1)),
        0,
    );
    let run_handle = scope.root_nanbox_f64(run);
    console_set_field(&obj_handle, "run", &run_handle);
    obj_handle.with_mut_ptr::<crate::object::ObjectHeader, _>(|obj| {
        crate::value::js_nanbox_pointer(obj as i64)
    })
}

/// Debug trace for module initialization order.
/// Called before each _perry_init_* call to identify which module crashes.
/// No-op in release builds; re-enable eprintln for debugging.
#[unsafe(no_mangle)]
pub extern "C" fn perry_debug_trace_init(_index: i64, _name_ptr: *const u8, _name_len: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_debug_trace_init_done(_index: i64) {}

// === console.time / timeEnd / timeLog ===
//
// Per-thread map from label string to start Instant. Matches Node's
// behavior of warning on duplicate labels and on missing labels.

use std::cell::RefCell;
use std::collections::HashMap;
use std::time::Instant;

// `perry_thread_local!` (see `async_context::ACTIVE_CONTEXT`): no accessor
// pointer survives into an out-of-line `LocalKey::with`.
crate::perry_thread_local! {
    // Keep RandomState for user-provided labels; only construct it on a write.
    // The Option and any populated map retain normal thread-exit destruction.
    static CONSOLE_TIMERS: RefCell<Option<HashMap<String, Instant>>> = const { RefCell::new(None) };
    static CONSOLE_COUNTERS: RefCell<Option<HashMap<String, u64>>> = const { RefCell::new(None) };
}

pub(crate) const CONSOLE_INSTANCE_CLASS_ID: u32 = 0xFFFF_0083;

pub(crate) fn is_console_instance_method_name(method_name: &str) -> bool {
    matches!(
        method_name,
        "log"
            | "info"
            | "debug"
            | "dir"
            | "dirxml"
            | "error"
            | "warn"
            | "count"
            | "countReset"
            | "group"
            | "groupCollapsed"
            | "groupEnd"
            | "clear"
            | "profile"
            | "profileEnd"
            | "timeStamp"
    )
}

pub(crate) fn is_console_instance_value(value: f64) -> bool {
    let jsval = JSValue::from_bits(value.to_bits());
    if !jsval.is_pointer() {
        return false;
    }
    let obj = jsval.as_pointer::<crate::object::ObjectHeader>();
    if crate::value::addr_class::is_handle_band(obj as usize) {
        return false;
    }
    unsafe { (*obj).class_id == CONSOLE_INSTANCE_CLASS_ID }
}

// Private GC state: streams, counter object, indentation and ignoreErrors.
// All JS edges are ordinary array slots; the instance owns the state through meta.
unsafe fn console_instance_state(
    obj: *const crate::object::ObjectHeader,
) -> Option<*mut crate::array::ArrayHeader> {
    // A1_UNPROVEN: record-first: console instance layout word (kind-A/B question for S0f).
    if crate::meta_read!(crate::meta_obj_runtime_born!(obj as *mut _)).is_null() {
        return None;
    }
    // A1_UNPROVEN: record-first: console instance layout word (kind-A/B question for S0f).
    let word = (*crate::meta_read!(crate::meta_obj_runtime_born!(obj as *mut _))).native_state;
    (word & crate::value::TAG_MASK == crate::value::POINTER_TAG)
        .then_some((word & crate::value::POINTER_MASK) as *mut crate::array::ArrayHeader)
}

unsafe fn install_console_instance_state(
    obj: *mut crate::object::ObjectHeader,
    stdout: f64,
    stderr: f64,
    ignore_errors: bool,
) {
    let _no_move = crate::gc::GcSuppressScope::new();
    let state = crate::array::js_array_alloc(5);
    let counters = crate::object::js_object_alloc(0, 0);
    crate::object::js_object_set_prototype_of(
        crate::value::js_nanbox_pointer(counters as i64),
        f64::from_bits(crate::value::TAG_NULL),
    );
    for word in [
        stdout,
        stderr,
        crate::value::js_nanbox_pointer(counters as i64),
        0.0,
        if ignore_errors { 1.0 } else { 0.0 },
    ] {
        crate::array::js_array_push_f64(state, word);
    }
    // A1_UNPROVEN: install_console_instance_state(obj) parameter, no type test (record-first: the receiver layout word; kind-A/B question for S0f).
    let meta = crate::object::object_meta_ensure(
        crate::meta_obj_runtime_born!(obj),
        crate::object::MetaReason::RuntimeHandle,
    );
    crate::gc::satb_pre_store(std::ptr::addr_of!((*meta).native_state));
    (*meta).native_state = crate::value::JSValue::pointer(state.cast()).bits();
    crate::gc::runtime_write_barrier_slot(
        meta as usize,
        std::ptr::addr_of_mut!((*meta).native_state) as usize,
        (*meta).native_state,
    );
}

#[cfg(test)]
pub(crate) unsafe fn test_seed_console_instance(owner: usize, stdout: f64, stderr: f64) {
    install_console_instance_state(
        owner as *mut crate::object::ObjectHeader,
        stdout,
        stderr,
        true,
    );
}

unsafe fn label_from_str_ptr(ptr: *const StringHeader) -> String {
    if ptr.is_null() || (ptr as usize) < 0x1000 {
        return "default".to_string();
    }
    let len = (*ptr).byte_len as usize;
    let data = (ptr as *const u8).add(std::mem::size_of::<StringHeader>());
    let bytes = std::slice::from_raw_parts(data, len);
    std::str::from_utf8(bytes).unwrap_or("default").to_string()
}

fn format_elapsed(dur: std::time::Duration) -> String {
    let ms = dur.as_secs_f64() * 1000.0;
    if ms < 1.0 {
        format!("{:.3}ms", ms)
    } else if ms < 1000.0 {
        format!("{:.3}ms", ms)
    } else {
        format!("{:.3}s", dur.as_secs_f64())
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_console_time(label_ptr: *const StringHeader) {
    // Capture wall-clock start before any string decoding or TLS overhead
    // so the stored Instant reflects the call site, not the bookkeeping cost.
    let start = Instant::now();
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    crate::snap_census::clock_input("clock.console_time", 0);
    let label = unsafe { label_from_str_ptr(label_ptr) };
    // Warn after the borrow ends: the line can run a user
    // `process.stderr.write`, which may call console.* again.
    let existed = CONSOLE_TIMERS.with(
        #[inline(never)]
        |t| {
            let mut map = t.borrow_mut();
            let map = map.get_or_insert_with(HashMap::new);
            map.insert(label.clone(), start).is_some()
        },
    );
    if existed {
        eprintln!(
            "Warning: Label '{}' already exists for console.time()",
            label
        );
    }
}

fn console_type_error_for_symbol_label() -> ! {
    let msg = "Cannot convert a Symbol value to a string";
    let msg_str = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::exception::throw_core(crate::error::CoreError::type_error(msg_str))
}

fn console_label_from_value(value: f64) -> *const StringHeader {
    let jsval = JSValue::from_bits(value.to_bits());
    if jsval.is_undefined() {
        let s = "default";
        return crate::string::js_string_from_bytes(s.as_ptr(), s.len() as u32);
    }
    if jsval.is_pointer() {
        let ptr = jsval.as_pointer::<u8>() as usize;
        if crate::symbol::is_registered_symbol(ptr) {
            console_type_error_for_symbol_label();
        }
    }
    js_string_coerce(value) as *const StringHeader
}

/// Node's timers read an object label twice: `time::${label}` names the trace
/// event before the store coerces it again for its key.
fn console_timer_label_from_value(value: f64) -> *const StringHeader {
    let jsval = JSValue::from_bits(value.to_bits());
    if !jsval.is_reference() {
        return console_label_from_value(value);
    }
    // The first `toString` can collect and move the label: reload it.
    let scope = crate::gc::RuntimeHandleScope::new();
    let label = scope.root_nanbox_f64(value);
    console_label_from_value(label.get_nanbox_f64());
    console_label_from_value(label.get_nanbox_f64())
}

fn undefined_value() -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

fn null_or_undefined(value: f64) -> bool {
    matches!(
        value.to_bits(),
        crate::value::TAG_NULL | crate::value::TAG_UNDEFINED
    )
}

fn object_property(value: f64, name: &[u8]) -> f64 {
    let jsval = JSValue::from_bits(value.to_bits());
    if !jsval.is_pointer() {
        return undefined_value();
    }
    let obj = jsval.as_pointer::<crate::object::ObjectHeader>();
    if obj.is_null() {
        return undefined_value();
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj = scope.root_raw_const_ptr(obj);
    let key = crate::string::js_string_from_bytes(name.as_ptr(), name.len() as u32);
    obj.with_const_ptr(|obj| {
        f64::from_bits(crate::object::js_object_get_field_by_name(obj, key).bits())
    })
}

fn value_gc_type(value: f64) -> Option<u8> {
    let jsval = JSValue::from_bits(value.to_bits());
    if !jsval.is_pointer() {
        return None;
    }
    let ptr = jsval.as_pointer::<u8>();
    if ptr.is_null() || (ptr as usize) < 0x10000 || ((ptr as u64) >> 48) != 0 {
        return None;
    }
    let gc_header = unsafe { &*(ptr.sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader) };
    Some(gc_header.obj_type)
}

fn is_plain_object(value: f64) -> bool {
    matches!(value_gc_type(value), Some(crate::gc_object_type_pat!()))
}

#[cold]
fn throw_console_writable_stream(stream_name: &str) -> ! {
    // Mirror Node's `ERR_CONSOLE_WRITABLE_STREAM` wording, which names the
    // offending stream (e.g. "... instance for stdout").
    let msg = format!("Console expects a writable stream instance for {stream_name}");
    let bytes = msg.as_bytes();
    let s = crate::string::js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
    crate::node_submodules::register_error_code_pub(s, "ERR_CONSOLE_WRITABLE_STREAM");
    crate::exception::throw_core(crate::error::CoreError::type_error(s))
}

/// True when `value` is callable, matching Node's `typeof x === "function"`.
/// Reuses the canonical `typeof` implementation so closures, function
/// references and class refs are all classified consistently.
fn is_callable(value: f64) -> bool {
    let header = crate::builtins::arithmetic::js_value_typeof(value);
    if header.is_null() {
        return false;
    }
    unsafe {
        let len = (*header).byte_len as usize;
        let data = (header as *const u8).add(std::mem::size_of::<crate::string::StringHeader>());
        std::slice::from_raw_parts(data, len) == b"function"
    }
}

/// True when `value` is an object that exposes a callable `write` method, which
/// is Node's definition of an acceptable Console stream.
fn has_write_method(value: f64) -> bool {
    if null_or_undefined(value) {
        return false;
    }
    is_callable(object_property(value, b"write"))
}

fn color_mode_received(value: f64) -> String {
    let jsval = JSValue::from_bits(value.to_bits());
    if jsval.is_null() {
        return "null".to_string();
    }
    if jsval.is_undefined() {
        return "undefined".to_string();
    }
    if jsval.is_bool() {
        return jsval.as_bool().to_string();
    }
    if jsval.is_number() {
        let n = jsval.as_number();
        if n.fract() == 0.0 && n.is_finite() {
            return (n as i64).to_string();
        }
        return n.to_string();
    }
    if crate::validators::is_string(value) {
        return format!("'{}'", jsvalue_string_content(value).unwrap_or_default());
    }
    format_jsvalue(value, 0)
}

#[cold]
fn throw_invalid_color_mode(value: f64) -> ! {
    let message = format!(
        "The argument 'colorMode' must be one of: 'auto', true, false. Received {}",
        color_mode_received(value)
    );
    crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_VALUE");
}

fn validate_console_constructor_options(options: f64) {
    if !is_plain_object(options) {
        return;
    }

    let scope = crate::gc::RuntimeHandleScope::new();
    let options = scope.root_nanbox_f64(options);
    let inspect_options = object_property(options.get_nanbox_f64(), b"inspectOptions");
    if !JSValue::from_bits(inspect_options.to_bits()).is_undefined()
        && !is_plain_object(inspect_options)
    {
        let message = format!(
            "The \"options.inspectOptions\" property must be of type object. Received {}",
            crate::fs::validate::describe_received(inspect_options)
        );
        crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
    }

    let color_mode = object_property(options.get_nanbox_f64(), b"colorMode");
    let color_mode_value = JSValue::from_bits(color_mode.to_bits());
    if !color_mode_value.is_undefined()
        && !color_mode_value.is_bool()
        && !(color_mode_value.is_any_string()
            && jsvalue_string_content(color_mode).as_deref() == Some("auto"))
    {
        throw_invalid_color_mode(color_mode);
    }

    let group_indentation = object_property(options.get_nanbox_f64(), b"groupIndentation");
    if !JSValue::from_bits(group_indentation.to_bits()).is_undefined() {
        crate::fs::validate::validate_int32(group_indentation, "groupIndentation", 0, 1000);
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_console_new(options: f64) -> f64 {
    // Both `new Console(stdout, stderr?)` and `new Console(options)` are
    // normalized by codegen into a single value exposing `.stdout` / `.stderr`.
    // The lone exception is `new Console(stream)` where the single positional
    // argument is itself a writable stream — there it has no `.stdout` of its
    // own, so detect that case by checking whether the argument is itself a
    // writable stream.
    let scope = crate::gc::RuntimeHandleScope::new();
    let options = scope.root_nanbox_f64(options);
    let stdout_prop = scope.root_nanbox_f64(object_property(options.get_nanbox_f64(), b"stdout"));

    let (stdout, stderr_candidate, options_value) =
        if !null_or_undefined(stdout_prop.get_nanbox_f64()) {
            (
                stdout_prop,
                scope.root_nanbox_f64(object_property(options.get_nanbox_f64(), b"stderr")),
                options,
            )
        } else if has_write_method(options.get_nanbox_f64()) {
            (
                options,
                scope.root_nanbox_f64(undefined_value()),
                scope.root_nanbox_f64(undefined_value()),
            )
        } else {
            (
                stdout_prop,
                scope.root_nanbox_f64(object_property(options.get_nanbox_f64(), b"stderr")),
                options,
            )
        };
    let ignore_errors =
        unsafe { decode_dir_bool_option(options.get_nanbox_f64(), "ignoreErrors") }.unwrap_or(true);
    js_console_new_resolved(
        stdout.get_nanbox_f64(),
        stderr_candidate.get_nanbox_f64(),
        ignore_errors,
        options_value.get_nanbox_f64(),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn js_console_new2(stdout: f64, stderr_candidate: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stdout = scope.root_nanbox_f64(stdout);
    let stderr = scope.root_nanbox_f64(stderr_candidate);
    let has_options_stdout =
        !null_or_undefined(object_property(stdout.get_nanbox_f64(), b"stdout"));
    if null_or_undefined(stderr.get_nanbox_f64()) && has_options_stdout {
        return js_console_new(stdout.get_nanbox_f64());
    }
    js_console_new_resolved(
        stdout.get_nanbox_f64(),
        stderr.get_nanbox_f64(),
        true,
        undefined_value(),
    )
}

fn js_console_new_resolved(
    stdout: f64,
    stderr_candidate: f64,
    ignore_errors: bool,
    options_value: f64,
) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let stdout = scope.root_nanbox_f64(stdout);
    let stderr = scope.root_nanbox_f64(if null_or_undefined(stderr_candidate) {
        stdout.get_nanbox_f64()
    } else {
        stderr_candidate
    });
    let options = scope.root_nanbox_f64(options_value);
    if !has_write_method(stdout.get_nanbox_f64()) {
        throw_console_writable_stream("stdout");
    }
    if !has_write_method(stderr.get_nanbox_f64()) {
        throw_console_writable_stream("stderr");
    }
    validate_console_constructor_options(options.get_nanbox_f64());
    let obj = crate::object::js_object_alloc(CONSOLE_INSTANCE_CLASS_ID, 0);
    unsafe {
        install_console_instance_state(
            obj,
            stdout.get_nanbox_f64(),
            stderr.get_nanbox_f64(),
            ignore_errors,
        );
    }
    crate::value::js_nanbox_pointer(obj as i64)
}

enum ConsoleInstanceAction<'scope> {
    Write {
        stream: crate::gc::RuntimeHandle<'scope>,
        line: String,
        stderr: bool,
    },
    Noop,
}

fn format_console_instance_args(args: &[f64]) -> String {
    let scope = crate::gc::RuntimeHandleScope::new();
    let args: Vec<_> = args
        .iter()
        .map(|&value| scope.root_nanbox_f64(value))
        .collect();
    let arr = scope.root_raw_mut_ptr(crate::array::js_array_alloc(args.len() as u32));
    for arg in args {
        let next = arr.with_mut_ptr(|a| crate::array::js_array_push_f64(a, arg.get_nanbox_f64()));
        arr.set_raw_mut_ptr(next);
    }
    jsvalue_string_content(arr.with_const_ptr(js_util_format)).unwrap_or_default()
}

fn console_instance_label(args: &[f64]) -> String {
    let label_value = args.first().copied().unwrap_or_else(undefined_value);
    unsafe { label_from_str_ptr(console_label_from_value(label_value)) }
}

fn console_instance_write(stream: f64, line: &str, stderr: bool) {
    if null_or_undefined(stream) {
        if stderr {
            eprintln!("{line}");
        } else {
            println!("{line}");
        }
        return;
    }

    let mut chunk = String::with_capacity(line.len() + 1);
    chunk.push_str(line);
    chunk.push('\n');
    let scope = crate::gc::RuntimeHandleScope::new();
    let stream = scope.root_nanbox_f64(stream);
    let chunk_ptr = crate::string::js_string_from_bytes(chunk.as_ptr(), chunk.len() as u32);
    let chunk_value = f64::from_bits(JSValue::string_ptr(chunk_ptr).bits());
    let args = [chunk_value];
    unsafe {
        let _ = crate::object::js_native_call_method(
            stream.get_nanbox_f64(),
            b"write".as_ptr() as *const i8,
            5,
            args.as_ptr(),
            args.len(),
        );
    }
}

pub(crate) unsafe fn try_console_instance_method_dispatch(
    obj: *const crate::object::ObjectHeader,
    method_name: &str,
    args_ptr: *const f64,
    args_len: usize,
) -> Option<f64> {
    if obj.is_null() || (*obj).class_id != CONSOLE_INSTANCE_CLASS_ID {
        return None;
    }
    let args = if args_ptr.is_null() || args_len == 0 {
        &[][..]
    } else {
        std::slice::from_raw_parts(args_ptr, args_len)
    };

    let scope = crate::gc::RuntimeHandleScope::new();
    let args: Vec<_> = args
        .iter()
        .map(|&value| scope.root_nanbox_f64(value))
        .collect();
    let current_args = || {
        args.iter()
            .map(|value| value.get_nanbox_f64())
            .collect::<Vec<_>>()
    };
    let action = {
        let state = scope.root_raw_mut_ptr(console_instance_state(obj)?);
        let slot = |index| state.with_const_ptr(|s| crate::array::js_array_get(s, index).bits());
        let stdout = f64::from_bits(slot(0));
        let stderr = f64::from_bits(slot(1));
        let counters = (slot(2) & crate::value::POINTER_MASK) as *mut crate::object::ObjectHeader;
        let stdout = scope.root_nanbox_f64(stdout);
        let stderr = scope.root_nanbox_f64(stderr);
        let counters = scope.root_raw_mut_ptr(counters);
        let depth = f64::from_bits(slot(3)) as usize;
        let indent = "  ".repeat(depth);
        match method_name {
            "log" | "info" | "debug" | "dir" | "dirxml" => Some(ConsoleInstanceAction::Write {
                stream: stdout,
                line: format!("{indent}{}", format_console_instance_args(&current_args())),
                stderr: false,
            }),
            "error" | "warn" => Some(ConsoleInstanceAction::Write {
                stream: stderr,
                line: format!("{indent}{}", format_console_instance_args(&current_args())),
                stderr: true,
            }),
            "count" => {
                let label = console_instance_label(&current_args());
                let key = scope.root_raw_const_ptr(crate::string::js_string_from_bytes(
                    label.as_ptr(),
                    label.len() as u32,
                ));
                let previous = counters.with_const_ptr(|c| {
                    key.with_const_ptr(|k| crate::object::js_object_get_field_by_name(c, k))
                });
                let count = if previous.is_undefined() {
                    1.0
                } else {
                    f64::from_bits(previous.bits()) + 1.0
                };
                counters.with_mut_ptr(|c| {
                    key.with_const_ptr(|k| crate::object::js_object_set_field_by_name(c, k, count))
                });
                Some(ConsoleInstanceAction::Write {
                    stream: stdout,
                    line: format!("{indent}{label}: {count}"),
                    stderr: false,
                })
            }
            "countReset" => {
                let label = console_instance_label(&current_args());
                let key = scope.root_raw_const_ptr(crate::string::js_string_from_bytes(
                    label.as_ptr(),
                    label.len() as u32,
                ));
                let missing = counters
                    .with_const_ptr(|c| {
                        key.with_const_ptr(|k| crate::object::js_object_get_field_by_name(c, k))
                    })
                    .is_undefined();
                counters.with_mut_ptr(|c| {
                    key.with_const_ptr(|k| crate::object::js_object_delete_field(c, k))
                });
                if missing {
                    Some(ConsoleInstanceAction::Write {
                        stream: stderr,
                        line: format!("Warning: Count for '{label}' does not exist"),
                        stderr: true,
                    })
                } else {
                    Some(ConsoleInstanceAction::Noop)
                }
            }
            "group" | "groupCollapsed" => {
                let line = if args.is_empty() {
                    None
                } else {
                    Some(format!(
                        "{indent}{}",
                        format_console_instance_args(&current_args())
                    ))
                };
                state.with_mut_ptr(|s| crate::array::js_array_set_f64(s, 3, (depth + 1) as f64));
                line.map(|line| ConsoleInstanceAction::Write {
                    stream: stdout,
                    line,
                    stderr: false,
                })
                .or(Some(ConsoleInstanceAction::Noop))
            }
            "groupEnd" => {
                state.with_mut_ptr(|s| {
                    crate::array::js_array_set_f64(s, 3, depth.saturating_sub(1) as f64)
                });
                Some(ConsoleInstanceAction::Noop)
            }
            "clear" | "profile" | "profileEnd" | "timeStamp" => Some(ConsoleInstanceAction::Noop),
            _ => None,
        }
    }?;

    match action {
        ConsoleInstanceAction::Write {
            stream,
            line,
            stderr,
        } => console_instance_write(stream.get_nanbox_f64(), &line, stderr),
        ConsoleInstanceAction::Noop => {}
    }
    Some(undefined_value())
}

#[unsafe(no_mangle)]
pub extern "C" fn js_console_time_value(label_value: f64) {
    js_console_time(console_timer_label_from_value(label_value));
}

#[unsafe(no_mangle)]
pub extern "C" fn js_console_time_end_value(label_value: f64) {
    js_console_time_end(console_timer_label_from_value(label_value));
}

#[unsafe(no_mangle)]
pub extern "C" fn js_console_time_log_value(label_value: f64) {
    js_console_time_log(console_timer_label_from_value(label_value));
}

#[unsafe(no_mangle)]
pub extern "C" fn js_console_count_value(label_value: f64) {
    js_console_count(console_label_from_value(label_value));
}

fn warn_console_count_missing(label: &str) {
    eprintln!("Warning: Count for '{}' does not exist", label);
}

#[unsafe(no_mangle)]
pub extern "C" fn js_console_count_reset_value(label_value: f64) {
    let jsval = JSValue::from_bits(label_value.to_bits());
    if jsval.is_undefined() || jsval.is_any_string() {
        js_console_count_reset(console_label_from_value(label_value));
        return;
    }
    if jsval.is_pointer() {
        let ptr = jsval.as_pointer::<u8>() as usize;
        if crate::symbol::is_registered_symbol(ptr) {
            console_type_error_for_symbol_label();
        }
    }

    // Node's current countReset checks the raw label against its counter map
    // before deleting `${label}`. Non-string labels counted under their string
    // form therefore warn and do not reset.
    let label_ptr = js_string_coerce(label_value) as *const StringHeader;
    let label = unsafe { label_from_str_ptr(label_ptr) };
    warn_console_count_missing(&label);
}

#[unsafe(no_mangle)]
pub extern "C" fn js_console_time_end(label_ptr: *const StringHeader) {
    let label = unsafe { label_from_str_ptr(label_ptr) };
    // Print after the borrow ends: the line can run a user
    // `process.stdout.write`, which may call console.* again.
    let start = CONSOLE_TIMERS.with(
        #[inline(never)]
        |t| t.borrow_mut().as_mut().and_then(|map| map.remove(&label)),
    );
    match start {
        Some(start) => println!("{}: {}", label, format_elapsed(start.elapsed())),
        None => eprintln!("Warning: No such label '{}' for console.timeEnd()", label),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn js_console_time_log(label_ptr: *const StringHeader) {
    console_time_log(unsafe { label_from_str_ptr(label_ptr) }, std::ptr::null());
}

#[unsafe(no_mangle)]
pub extern "C" fn js_console_time_log_spread(
    label_value: f64,
    args_arr: *const crate::array::ArrayHeader,
) {
    let label_ptr = console_timer_label_from_value(label_value);
    console_time_log(unsafe { label_from_str_ptr(label_ptr) }, args_arr);
}

fn console_time_log(label: String, args_arr: *const crate::array::ArrayHeader) {
    let start =
        CONSOLE_TIMERS.with(|t| t.borrow().as_ref().and_then(|map| map.get(&label).copied()));
    match start {
        Some(start) => {
            let mut line = format!("{}: {}", label, format_elapsed(start.elapsed()));
            if !args_arr.is_null() {
                let formatted = js_util_format(args_arr);
                let extra = jsvalue_string_content(formatted).unwrap_or_default();
                if !extra.is_empty() {
                    line.push(' ');
                    line.push_str(&extra);
                }
            }
            println!("{}", line);
        }
        None => eprintln!("Warning: No such label '{}' for console.timeLog()", label),
    }
}

// === console.count / countReset ===

#[unsafe(no_mangle)]
pub extern "C" fn js_console_count(label_ptr: *const StringHeader) {
    let label = unsafe { label_from_str_ptr(label_ptr) };
    let count = CONSOLE_COUNTERS.with(|c| {
        let mut map = c.borrow_mut();
        let entry = map
            .get_or_insert_with(HashMap::new)
            .entry(label.clone())
            .or_insert(0);
        *entry += 1;
        *entry
    });
    println!("{}: {}", label, count);
}

#[unsafe(no_mangle)]
pub extern "C" fn js_console_count_reset(label_ptr: *const StringHeader) {
    let label = unsafe { label_from_str_ptr(label_ptr) };
    if label == "NaN" {
        warn_console_count_missing(&label);
        return;
    }
    let removed = CONSOLE_COUNTERS.with(
        #[inline(never)]
        |c| c.borrow_mut().as_mut().and_then(|map| map.remove(&label)),
    );
    if removed.is_none() {
        warn_console_count_missing(&label);
    }
}

// === console.group / groupEnd / groupCollapsed ===
//
// Just print the label like console.log; we don't track indent yet.

// Thread-local indent level for console.group. Each call to
// console.group() increments, each groupEnd() decrements. The
// common console.log path prefixes output with `"  ".repeat(level)`
// when level > 0 to match Node's visual indentation.
thread_local! {
    pub(crate) static CONSOLE_GROUP_INDENT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Return the current indent prefix (two spaces per level).
pub(crate) fn console_group_prefix() -> String {
    CONSOLE_GROUP_INDENT.with(|l| "  ".repeat(l.get()))
}

#[unsafe(no_mangle)]
pub extern "C" fn js_console_group(label_ptr: *const StringHeader) {
    let label = unsafe { label_from_str_ptr(label_ptr) };
    println!("{}{}", console_group_prefix(), label);
    CONSOLE_GROUP_INDENT.with(|l| l.set(l.get() + 1));
}

/// Called after the label is printed via the common console.log
/// path; just bumps the indent level.
#[unsafe(no_mangle)]
pub extern "C" fn js_console_group_begin() {
    CONSOLE_GROUP_INDENT.with(|l| l.set(l.get() + 1));
}

#[unsafe(no_mangle)]
pub extern "C" fn js_console_group_end() {
    CONSOLE_GROUP_INDENT.with(|l| {
        let cur = l.get();
        if cur > 0 {
            l.set(cur - 1);
        }
    });
}

// === console.assert ===
//
// Prints "Assertion failed" + the message args when the condition is false.

#[unsafe(no_mangle)]
pub extern "C" fn js_console_assert(cond: f64, msg_ptr: *const StringHeader) {
    use crate::value::js_is_truthy;
    if js_is_truthy(cond) != 0 {
        return;
    }
    let msg = unsafe {
        if msg_ptr.is_null() || (msg_ptr as usize) < 0x1000 {
            String::new()
        } else {
            let len = (*msg_ptr).byte_len as usize;
            let data = (msg_ptr as *const u8).add(std::mem::size_of::<StringHeader>());
            let bytes = std::slice::from_raw_parts(data, len);
            std::str::from_utf8(bytes).unwrap_or("").to_string()
        }
    };
    if msg.is_empty() {
        eprintln!("Assertion failed");
    } else {
        eprintln!("Assertion failed: {}", msg);
    }
}

/// `console.assert(cond, ...messages)` — multi-arg form. The codegen
/// bundles all the message args (everything after the cond) into a
/// heap array and passes the raw array pointer here. We format the
/// messages by calling `format_jsvalue` on each element and joining
/// with spaces, mirroring Node's `util.format` behavior for simple
/// inputs (numbers, strings, objects).
#[unsafe(no_mangle)]
pub extern "C" fn js_console_assert_spread(cond: f64, args_arr_handle: i64) {
    use crate::value::js_is_truthy;
    if js_is_truthy(cond) != 0 {
        return;
    }

    let arr_ptr = (args_arr_handle & 0x0000_FFFF_FFFF_FFFF) as *const crate::array::ArrayHeader;
    if arr_ptr.is_null() {
        eprintln!("Assertion failed");
        return;
    }
    unsafe {
        if (*arr_ptr).length == 0 {
            eprintln!("Assertion failed");
            return;
        }
        let elements = crate::array::array_elements_ptr(arr_ptr) as *const f64;
        let first_is_text = crate::validators::is_string(*elements);
        let formatted = js_util_format(arr_ptr);
        let msg = jsvalue_string_content(formatted).unwrap_or_default();
        if msg.is_empty() {
            eprintln!("Assertion failed");
        } else if first_is_text {
            eprintln!("Assertion failed: {}", msg);
        } else {
            eprintln!("Assertion failed {}", msg);
        }
    }
}

// === console.trace ===
//
// Node writes `Trace: <msg>` + a JS stack trace to **stderr**. Perry's stack
// traces are intentionally coarse (see `error.rs` `make_stack`: "Real stack
// traces are not implemented"), so console.trace emits the same `at <anonymous>`
// frame `Error().stack` does. We deliberately do NOT use
// `std::backtrace::Backtrace::force_capture()`: it pulled the std DWARF
// symbolizer (gimli/addr2line/dwarf, ~143KB) into every binary, and on stripped
// release builds every frame symbolicated to `__mh_execute_header` anyway.
#[unsafe(no_mangle)]
pub extern "C" fn js_console_trace(value: f64) {
    let value = key_as_text(value);
    let jsval = JSValue::from_bits(value.to_bits());
    if jsval.is_undefined() {
        eprintln!("Trace");
    } else if jsval.is_string() {
        let ptr = jsval.as_string_ptr();
        if ptr.is_null() {
            eprintln!("Trace");
        } else {
            unsafe {
                let len = (*ptr).byte_len as usize;
                let data = (ptr as *const u8).add(std::mem::size_of::<StringHeader>());
                let bytes = std::slice::from_raw_parts(data, len);
                eprintln!("Trace: {}", crate::util_usv::printable_text(bytes));
            }
        }
    } else {
        eprintln!("Trace: {}", format_jsvalue(value, 0));
    }
    // Perry stack traces are intentionally coarse (error.rs make_stack:
    // "Real stack traces are not implemented") — match `Error().stack`
    // and drop the std DWARF symbolizer (gimli/addr2line/dwarf ~143KB) that
    // `Backtrace::force_capture()` pulls into every binary; on stripped
    // release builds those frames are all `__mh_execute_header` anyway.
    emit_console_trace_stack();
}

#[unsafe(no_mangle)]
pub extern "C" fn js_console_trace_spread(arr_ptr: *const crate::array::ArrayHeader) {
    if arr_ptr.is_null() {
        js_console_trace(f64::from_bits(JSValue::undefined().bits()));
        return;
    }
    let formatted = js_util_format(arr_ptr);
    let text = jsvalue_string_content(formatted).unwrap_or_default();
    if text.is_empty() {
        eprintln!("Trace");
    } else {
        eprintln!("Trace: {}", text);
    }
    emit_console_trace_stack();
}

fn emit_console_trace_stack() {
    // Coarse JS frame, consistent with `Error().stack`. Avoids
    // `std::backtrace::Backtrace` so the std DWARF symbolizer is not linked.
    eprintln!("    at <anonymous>");
}

// === console.clear ===
//
// Node (`lib/internal/console/constructor.js`): only when stdout is a TTY and
// `TERM` is not `dumb`, `cursorTo(0, 0)` then `clearScreenDown()` — the bytes
// `\x1b[1;1H\x1b[0J`. When stdout is piped or redirected it is a no-op, so
// emitting anything there would diff against Node in captured output.
//
// #9493: the fragment has no newline, so it sat in Rust's line-buffered
// stdout, and `process.exit()` — which terminates through `_exit` without
// flushing — swallowed it. Node's TTY writes are synchronous, so it flushes
// here. The old sequence (`\x1b[2J\x1b[H`) also differed from Node's.

#[unsafe(no_mangle)]
pub extern "C" fn js_console_clear() {
    use std::io::Write as _;
    let term_is_dumb = crate::agent_state::env::var_os("TERM").is_some_and(|term| term == "dumb");
    if crate::agent_state::stdio::stdout().is_terminal() && !term_is_dumb {
        // The crate's `print!` (the #9402 error-dropping writer), then an
        // explicit flush: nothing else would ever flush a newline-less
        // fragment before `_exit`.
        print!("\x1b[1;1H\x1b[0J");
        let _ = crate::agent_state::stdio::stdout().flush();
    }
}

/// Decode `options.depth` from a NaN-boxed `console.dir(value, options)`
/// second arg. Mirrors Node:
///   - missing key / non-object options → return `None` (caller defaults to 2)
///   - `null` → `Some(usize::MAX)` (unlimited)
///   - non-negative integer → that many levels of nesting
///   - negative or non-finite → clamp to 0 (matches Node's coerce-to-zero)
///
/// # Safety
///
/// `options_value` must be a valid NaN-boxed JSValue.
pub(crate) unsafe fn decode_dir_depth_option(options_value: f64) -> Option<usize> {
    let jsval = JSValue::from_bits(options_value.to_bits());
    if !jsval.is_pointer() {
        return None;
    }
    let ptr: *const crate::array::ArrayHeader = jsval.as_pointer();
    if ptr.is_null() || (ptr as usize) < 0x10000 || ((ptr as u64) >> 48) != 0 {
        return None;
    }
    // Confirm this is a regular object before dereferencing as ObjectHeader.
    let gc_header = (ptr as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
    if crate::gc_type_is_not_object!((*gc_header).obj_type) {
        return None;
    }
    let obj_ptr = ptr as *const crate::object::ObjectHeader;
    let keys_array_view = crate::object::object_keys(obj_ptr);
    let keys_array = keys_array_view.arr();
    if keys_array.is_null() {
        return None;
    }
    let key_count = keys_array_view.count() as usize;
    for i in 0..key_count {
        let key_val = crate::array::js_array_get(keys_array, i as u32);
        if !key_val.is_string() {
            continue;
        }
        let key_ptr = key_val.as_string_ptr();
        if key_ptr.is_null() {
            continue;
        }
        let key_len = (*key_ptr).byte_len as usize;
        let key_data = (key_ptr as *const u8).add(std::mem::size_of::<StringHeader>());
        let key_bytes = std::slice::from_raw_parts(key_data, key_len);
        if key_bytes != b"depth" {
            continue;
        }
        let raw = f64::from_bits(crate::object::js_object_get_key_field(obj_ptr, i as u32).bits());
        let v = JSValue::from_bits(raw.to_bits());
        if v.is_null() {
            return Some(usize::MAX);
        }
        if v.is_number() {
            let n = v.as_number();
            if n.is_nan() {
                return Some(0);
            }
            if n.is_infinite() {
                return if n > 0.0 { Some(usize::MAX) } else { Some(0) };
            }
            let n_i = n as i64;
            return Some(if n_i < 0 { 0 } else { n_i as usize });
        }
        return None;
    }
    None
}

/// Decode `options.showHidden` from a NaN-boxed `console.dir` second arg.
/// Returns the bool value when present; `None` when the key is missing
/// or the options arg isn't an object. Node coerces any truthy value to
/// `true`; we accept either explicit `true`/`false` or non-zero numeric
/// values to match.
///
/// # Safety
///
/// `options_value` must be a valid NaN-boxed JSValue.
unsafe fn decode_dir_show_hidden_option(options_value: f64) -> Option<bool> {
    decode_dir_bool_option(options_value, "showHidden")
}

/// Generic boolean-option decoder for the options object passed to
/// `console.dir` / `util.inspect`. Honors Node's truthy/falsy coercion for
/// the common scalar shapes (bool, int, number, null/undefined). Returns
/// `None` when the option is absent so callers can supply a default.
pub(crate) unsafe fn decode_dir_bool_option(options_value: f64, option_name: &str) -> Option<bool> {
    let raw = decode_dir_option(options_value, option_name)?;
    let v = JSValue::from_bits(raw.to_bits());
    if v.is_bool() {
        return Some(v.as_bool());
    }
    if v.is_number() {
        let n = v.as_number();
        return Some(!n.is_nan() && n != 0.0);
    }
    Some(!v.is_null() && !v.is_undefined())
}

/// The value of an own option, as the program wrote it.
pub(crate) unsafe fn decode_dir_option(options_value: f64, option_name: &str) -> Option<f64> {
    decode_option_near(options_value, option_name, 0)
}

/// [`decode_dir_option`], looking first at the entry `near`.
pub(crate) unsafe fn decode_option_near(
    options_value: f64,
    option_name: &str,
    near: usize,
) -> Option<f64> {
    let jsval = JSValue::from_bits(options_value.to_bits());
    if !jsval.is_pointer() {
        return None;
    }
    let ptr: *const crate::array::ArrayHeader = jsval.as_pointer();
    if ptr.is_null() || (ptr as usize) < 0x10000 || ((ptr as u64) >> 48) != 0 {
        return None;
    }
    let gc_header = (ptr as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
    if crate::gc_type_is_not_object!((*gc_header).obj_type) {
        return None;
    }
    let obj_ptr = ptr as *const crate::object::ObjectHeader;
    let keys_array_view = crate::object::object_keys(obj_ptr);
    let keys_array = keys_array_view.arr();
    if keys_array.is_null() {
        return None;
    }
    let target = option_name.as_bytes();
    let key_count = keys_array_view.count() as usize;
    let near = near.min(key_count);
    for i in (near..key_count).chain(0..near) {
        let key_val = crate::array::js_array_get(keys_array, i as u32);
        if !key_val.is_string() {
            continue;
        }
        let key_ptr = key_val.as_string_ptr();
        if key_ptr.is_null() {
            continue;
        }
        let key_len = (*key_ptr).byte_len as usize;
        let key_data = (key_ptr as *const u8).add(std::mem::size_of::<StringHeader>());
        let key_bytes = std::slice::from_raw_parts(key_data, key_len);
        if key_bytes != target {
            continue;
        }
        return Some(f64::from_bits(
            crate::object::js_object_get_key_field(obj_ptr, i as u32).bits(),
        ));
    }
    None
}

/// `console.dir(value, options)` — formats `value` with the same surface used
/// by `console.log`, but honors `options.depth` (Node default: 2; #1199) and
/// `options.showHidden` (default: false; #1200).
///
/// # Safety
///
/// Both args must be valid NaN-boxed JSValues.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_console_dir_with_options(value: f64, options_value: f64) {
    // A getter of a length runs, and can move what is used after.
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let options = scope.root_nanbox_f64(options_value);
    let max_array_length = super::formatting::max_array_length_option(options.get_nanbox_f64());
    let break_length = super::formatting::break_length_option(options.get_nanbox_f64());
    let options_value = options.get_nanbox_f64();
    let max_depth = decode_dir_depth_option(options_value).unwrap_or(2);
    let show_hidden = decode_dir_show_hidden_option(options_value).unwrap_or(false);
    // Node's `console.dir` defaults to `customInspect: false`, surfacing the
    // hook as a regular `[Symbol(nodejs.util.inspect.custom)]: ...` property
    // instead of invoking it. The option is overridable via the second arg.
    // Refs #1201.
    let custom_inspect = decode_dir_bool_option(options_value, "customInspect").unwrap_or(false);
    let getters =
        decode_dir_option(options_value, "getters").map_or(Getters::None, Getters::from_option);
    let sorted = decode_dir_bool_option(options_value, "sorted").unwrap_or(false);
    let compact = decode_dir_bool_option(options_value, "compact").unwrap_or(true);
    let colors = decode_dir_bool_option(options_value, "colors").unwrap_or(false);
    let default = InspectSettings::DEFAULT;
    let settings = InspectSettings {
        max_array_length,
        break_length,
        depth: max_depth,
        colors,
        show_hidden,
        custom_inspect,
        getters,
        sorted,
        compact,
        is_compact_true: super::formatting::is_compact_true(&[options_value]),
        ..default
    };
    let options = if custom_inspect {
        super::formatting::primitive_options(options_value)
    } else {
        f64::from_bits(crate::value::TAG_UNDEFINED)
    };
    let _settings = InspectSettingsGuard::with_options(settings, options);
    let indent = console_group_prefix();
    let text = format_jsvalue(value.get_nanbox_f64(), 0);
    if indent.is_empty() {
        println!("{text}");
    } else {
        println!("{indent}{}", text.replace('\n', &format!("\n{indent}")));
    }
}

#[cfg(test)]
pub(crate) fn test_set_console_log_singleton(ptr: i64) {
    crate::gc::runtime_store_root_atomic_raw_i64(&CONSOLE_LOG_SINGLETON, ptr, Ordering::Release);
}

#[cfg(test)]
pub(crate) fn test_console_log_singleton() -> i64 {
    CONSOLE_LOG_SINGLETON.load(Ordering::Acquire)
}
