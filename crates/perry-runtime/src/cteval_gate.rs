//! CTEVAL dispatch gate: the runtime half of a `cteval!(dispatch)` entry.
//!
//! A `dispatch` entry reaches realm natives by value (a method looked up and
//! called by name, a property read that may hand back a function). The
//! runner binary's link wraps every such entry (`-Wl,--wrap=<entry>`, perry
//! `cteval::Session::wrap_args`): the program's calls of `<entry>` reach
//! `__wrap_<entry>` here, which checks, while a candidate init runs
//! ([`super::cteval::RUNNING`]), what the entry is about to call or hand
//! back, then calls the entry itself (`__real_<entry>`). A program link wraps
//! nothing: these functions are unreferenced there and the linker drops them,
//! so a program pays nothing for the gate.
//!
//! The rule: what a dispatch resolves must be a compiled function (its body
//! is part of the candidate set the compiler checked) or a builtin declared
//! pure by its realm path (`cteval!(pure: Set.prototype.add)` beside the
//! builtin's `#[realm(..)]`, collected by the compiler and handed to
//! [`js_cteval_declare`] by function info). Anything else trips: the init's module keeps its
//! normal init. A read that could run code before the entry decides (an
//! accessor or a Proxy on the chain) trips too. Undeclared means trip.

use std::sync::atomic::Ordering;

use crate::value::{POINTER_MASK, POINTER_TAG, STRING_TAG, TAG_MASK};

/// Info addresses of the builtins declared pure, sorted.
static DECLARED: std::sync::Mutex<Vec<usize>> = std::sync::Mutex::new(Vec::new());

/// The runner's first call in a capture: the function infos of the builtins
/// declared pure (`n` addresses; the compiler reads each from the realm
/// declaration of its path).
///
/// # Safety
/// `infos` holds `n` addresses.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_cteval_declare(infos: *const usize, n: usize) {
    if std::env::var_os("PERRY_CTEVAL_OUT").is_none() {
        return;
    }
    // SAFETY: the runner's constant table.
    let mut v = unsafe { std::slice::from_raw_parts(infos, n) }.to_vec();
    v.sort_unstable();
    *DECLARED.lock().unwrap_or_else(|e| e.into_inner()) = v;
}

/// The static info of a function value, if it is a closure.
fn closure_info(v: f64) -> Option<&'static crate::closure::JsFunctionInfo> {
    let bits = v.to_bits();
    if bits & !POINTER_MASK != POINTER_TAG {
        return None;
    }
    let ptr = (bits & POINTER_MASK) as usize;
    if !crate::closure::is_closure_ptr(ptr) {
        return None;
    }
    crate::closure::closure_info(ptr as *const crate::closure::ClosureHeader)
}

/// May the run call `v`? A compiled body, or a builtin declared pure.
fn admitted(v: f64) -> Result<(), String> {
    let Some(info) = closure_info(v) else {
        return Err("a callee that is no function value".to_owned());
    };
    admitted_info(info)
}

/// [`admitted`] for the callee's static info.
fn admitted_info(info: &crate::closure::JsFunctionInfo) -> Result<(), String> {
    if info.flags & perry_abi::FN_COMPILED_BODY != 0 {
        return Ok(());
    }
    let addr = info as *const _ as usize;
    if DECLARED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .binary_search(&addr)
        .is_ok()
    {
        return Ok(());
    }
    Err(format!(
        "a native function (info {addr:#x}) not declared pure"
    ))
}

/// Ends the running init: records why (the first trip wins) and throws, so
/// the init unwinds to the runner's trap. Recorded first, so an init that
/// catches the throw still trips.
#[cold]
fn trip(entry: &str, why: String) -> ! {
    let msg = format!("{entry}: {why}");
    {
        let mut t = super::cteval::TRIP
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if t.is_none() {
            *t = Some(msg.clone());
        }
    }
    let s = crate::string::js_string_from_bytes(msg.as_ptr(), msg.len() as u32);
    crate::exception::throw_open(crate::value::js_nanbox_string(s as i64))
}

#[inline(always)]
fn on() -> bool {
    super::cteval::RUNNING.load(Ordering::Relaxed)
}

/// What a call of `name` on `recv` runs: `Get(recv, name)`, read only when
/// that read runs no code (no accessor, no Proxy, no nullish receiver), and
/// it must be [`admitted`].
unsafe fn check_name(entry: &str, recv: f64, name: &[u8]) {
    if unsafe { crate::object::method_call::lookup_is_observable(recv, name) } {
        trip(
            entry,
            format!("reading `{}` can run code", String::from_utf8_lossy(name)),
        );
    }
    let v = unsafe { crate::object::method_call::spec_get_value(recv, name) };
    if let Err(why) = admitted(v) {
        trip(entry, format!("`{}`: {why}", String::from_utf8_lossy(name)));
    }
}

/// [`check_name`] for a key atom: a symbol key trips.
unsafe fn check_key(entry: &str, recv: f64, key_bits: u64) {
    if !crate::value::is_heap_string_bits(key_bits) {
        trip(entry, "a symbol-keyed dispatch".to_owned());
    }
    let key = (key_bits & POINTER_MASK) as *const crate::StringHeader;
    // SAFETY: a live interned key atom.
    let name = unsafe {
        std::slice::from_raw_parts(crate::string::string_data(key), (*key).byte_len as usize)
    };
    unsafe { check_name(entry, recv, name) }
}

/// [`check_name`] for a static dispatch id.
unsafe fn check_id(entry: &str, recv: f64, method_id: i64) {
    let mut scratch = [0u8; crate::value::SHORT_STRING_MAX_LEN];
    match crate::string::perry_string_ref_from_dispatch_id(method_id, &mut scratch) {
        // SAFETY: the id's name bytes.
        Some(r) => unsafe { check_name(entry, recv, std::slice::from_raw_parts(r.ptr, r.len)) },
        None => trip(entry, format!("a dispatch id with no name ({method_id})")),
    }
}

/// A value an entry hands back: a function value must be [`admitted`] (the
/// program may call it later with no runtime entry in between).
fn check_value(entry: &str, v: f64) {
    if closure_info(v).is_some() {
        if let Err(why) = admitted(v) {
            trip(entry, format!("read {why}"));
        }
    }
}

/// Runs `check` with `vals` rooted (the check's reads may collect) and hands
/// back their current values.
unsafe fn rooted<const N: usize>(vals: [f64; N], check: impl FnOnce([f64; N])) -> [f64; N] {
    let scope = crate::gc::RuntimeHandleScope::new();
    let handles = scope.root_nanbox_f64_slice(&vals);
    check(vals);
    let now = crate::gc::RuntimeHandleScope::refreshed_nanbox_f64_slice(&handles);
    let mut out = vals;
    out.copy_from_slice(&now);
    out
}

/// [`rooted`] for a caller's argument buffer, refreshed in place.
unsafe fn rooted_args(args: *const f64, argc: usize, check: impl FnOnce()) {
    if args.is_null() || argc == 0 {
        return check();
    }
    let scope = crate::gc::RuntimeHandleScope::new();
    // SAFETY: the caller's argument buffer of `argc` values.
    let handles = scope.root_nanbox_f64_slice(unsafe { std::slice::from_raw_parts(args, argc) });
    check();
    let now = crate::gc::RuntimeHandleScope::refreshed_nanbox_f64_slice(&handles);
    // SAFETY: the caller's own scratch for this call.
    unsafe { std::ptr::copy_nonoverlapping(now.as_ptr(), args as *mut f64, argc) };
}

/// `__wrap_<entry>`: the gate, then `__real_<entry>` (the linker binds it to
/// the entry; weak, so a link without `--wrap` needs no definition).
macro_rules! gate {
    ($abi:literal fn $entry:ident / $wrap:ident / $real:ident ($($a:ident: $t:ty),*) -> $r:ty, $call:ident $body:block) => {
        unsafe extern "C" {
            #[linkage = "extern_weak"]
            static $real: *const u8;
        }
        #[unsafe(no_mangle)]
        pub unsafe extern $abi fn $wrap($($a: $t),*) -> $r {
            // SAFETY: the linker binds `__real_<entry>` to the entry this
            // wraps, whose signature this is.
            let real: unsafe extern $abi fn($($t),*) -> $r = unsafe {
                let p = $real;
                assert!(!p.is_null(), concat!("cteval gate without ", stringify!($entry)));
                std::mem::transmute(p)
            };
            #[allow(unused_unsafe)]
            unsafe {
                let $call = |$($a: $t),*| real($($a),*);
                $body
                $call($($a),*)
            }
        }
    };
}

macro_rules! bm {
    ($entry:ident / $wrap:ident / $real:ident ($($a:ident),+)) => {
        gate!("C-unwind" fn $entry / $wrap / $real (site: u64, recv: f64, key: u64, method_id: i64, $($a: f64),+, text: *const std::ffi::c_char) -> f64, call {
            if on() {
                let [r, $($a),+] = rooted([recv, $($a),+], |[r, ..]| check_key(stringify!($entry), r, key));
                return call(site, r, key, method_id, $($a),+, text);
            }
        });
    };
}

bm!(js_bm_push1 / __wrap_js_bm_push1 / __real_js_bm_push1(a0));
bm!(js_bm_push2 / __wrap_js_bm_push2 / __real_js_bm_push2(a0, a1));
bm!(js_bm_push3 / __wrap_js_bm_push3 / __real_js_bm_push3(a0, a1, a2));
bm!(js_bm_push4 / __wrap_js_bm_push4 / __real_js_bm_push4(a0, a1, a2, a3));
bm!(js_bm_push5 / __wrap_js_bm_push5 / __real_js_bm_push5(a0, a1, a2, a3, a4));
bm!(js_bm_filter1 / __wrap_js_bm_filter1 / __real_js_bm_filter1(a0));

gate!("C-unwind" fn js_bm_lookup / __wrap_js_bm_lookup / __real_js_bm_lookup (dir: *const u8, recv: f64, key: u64, hash: u64, method_id: i64, families: u64) -> f64, call {
    if on() {
        let [r] = rooted([recv], |[r]| check_key("js_bm_lookup", r, key));
        return call(dir, r, key, hash, method_id, families);
    }
});

gate!("C-unwind" fn js_method_lookup / __wrap_js_method_lookup / __real_js_method_lookup (dir: *const u8, recv: f64, key: u64, hash: u64, method_id: i64) -> f64, call {
    if on() {
        let [r] = rooted([recv], |[r]| check_key("js_method_lookup", r, key));
        return call(dir, r, key, hash, method_id);
    }
});

gate!("C-unwind" fn js_method_call_slow_text / __wrap_js_method_call_slow_text / __real_js_method_call_slow_text (site: u64, recv: f64, key: u64, method_id: i64, args: *const f64, argc: usize, text: *const std::ffi::c_char) -> f64, call {
    if on() {
        let mut r = recv;
        rooted_args(args, argc, || r = rooted([recv], |[x]| check_key("js_method_call_slow_text", x, key))[0]);
        return call(site, r, key, method_id, args, argc, text);
    }
});

gate!("C-unwind" fn js_method_call_split_text / __wrap_js_method_call_split_text / __real_js_method_call_split_text (value: f64, site: u64, recv: f64, method_id: i64, args: *const f64, argc: usize, text: *const std::ffi::c_char) -> f64, call {
    if on() {
        let by_name = value.to_bits() == crate::object::method_call::METHOD_CALL_BY_NAME
            || value.to_bits() == crate::object::method_call::METHOD_CALL_BY_NAME_DIRECT;
        if !by_name {
            // The value its lookup half read (and gated): it must be callable here.
            if let Err(why) = admitted(value) {
                trip("js_method_call_split_text", why);
            }
            return call(value, site, recv, method_id, args, argc, text);
        }
        let mut r = recv;
        rooted_args(args, argc, || r = rooted([recv], |[x]| check_id("js_method_call_split_text", x, method_id))[0]);
        return call(value, site, r, method_id, args, argc, text);
    }
});

gate!("C-unwind" fn js_builtin_proto_generic_call0 / __wrap_js_builtin_proto_generic_call0 / __real_js_builtin_proto_generic_call0 (recv: f64, method_id: i64) -> f64, call {
    if on() {
        let [r] = rooted([recv], |[r]| check_id("js_builtin_proto_generic_call0", r, method_id));
        return call(r, method_id);
    }
});

gate!("C-unwind" fn js_builtin_proto_generic_call1 / __wrap_js_builtin_proto_generic_call1 / __real_js_builtin_proto_generic_call1 (recv: f64, method_id: i64, a0: f64) -> f64, call {
    if on() {
        let [r, x] = rooted([recv, a0], |[r, _]| check_id("js_builtin_proto_generic_call1", r, method_id));
        return call(r, method_id, x);
    }
});

gate!("C-unwind" fn js_builtin_proto_generic_call2 / __wrap_js_builtin_proto_generic_call2 / __real_js_builtin_proto_generic_call2 (recv: f64, method_id: i64, a0: f64, a1: f64) -> f64, call {
    if on() {
        let [r, x, y] = rooted([recv, a0, a1], |[r, _, _]| check_id("js_builtin_proto_generic_call2", r, method_id));
        return call(r, method_id, x, y);
    }
});

gate!("C-unwind" fn js_native_call_method_by_id / __wrap_js_native_call_method_by_id / __real_js_native_call_method_by_id (object: f64, method_id: i64, args: *const f64, argc: usize) -> f64, call {
    if on() {
        let mut r = object;
        rooted_args(args, argc, || r = rooted([object], |[x]| check_id("js_native_call_method_by_id", x, method_id))[0]);
        return call(r, method_id, args, argc);
    }
});

gate!("C-unwind" fn js_typed_feedback_native_call_method_by_id_text / __wrap_js_typed_feedback_native_call_method_by_id_text / __real_js_typed_feedback_native_call_method_by_id_text (site: u64, object: f64, method_id: i64, args: *const f64, argc: usize, text: *const std::ffi::c_char) -> f64, call {
    if on() {
        let mut r = object;
        rooted_args(args, argc, || r = rooted([object], |[x]| check_id("js_typed_feedback_native_call_method_by_id_text", x, method_id))[0]);
        return call(site, r, method_id, args, argc, text);
    }
});

gate!("C-unwind" fn js_native_call_method / __wrap_js_native_call_method / __real_js_native_call_method (object: f64, name: *const i8, len: usize, args: *const f64, argc: usize) -> f64, call {
    if on() {
        let mut r = object;
        // SAFETY: the site's name bytes.
        let bytes = std::slice::from_raw_parts(name as *const u8, len);
        rooted_args(args, argc, || r = rooted([object], |[x]| check_name("js_native_call_method", x, bytes))[0]);
        return call(r, name, len, args, argc);
    }
});

// A GC leaf read: nothing runs; a function value it hands back is checked.
gate!("C" fn perry_probe_get / __wrap_perry_probe_get / __real_perry_probe_get (dir: *const u8, obj_biased: i64, key: u64, hash: u64) -> f64, call {
    if on() {
        let v = call(dir, obj_biased, key, hash);
        check_value("perry_probe_get", v);
        return v;
    }
});

// An element read past the inline path: it must run no code (no accessor on
// the receiver or the default chain), and a function value it hands back is
// checked.
gate!("C" fn perry_array_read_cold_shared / __wrap_perry_array_read_cold_shared / __real_perry_array_read_cold_shared (receiver: f64, key: f64, control: u64) -> f64, call {
    if on() {
        if !crate::array::cteval_read_runs_no_code(receiver) {
            trip("perry_array_read_cold_shared", "an element read that can run code".to_owned());
        }
        let v = call(receiver, key, control);
        check_value("perry_array_read_cold_shared", v);
        return v;
    }
});

/// A call of a function value: the callee itself must be [`admitted`]. A
/// read declared pure may hand back any function value (a native included);
/// the call is where it would run, so the call is gated, whatever produced
/// the value.
fn check_callee(entry: &str, closure: *const crate::closure::ClosureHeader) {
    if closure.is_null() {
        trip(entry, "a call of no function value".to_owned());
    }
    let v = f64::from_bits(POINTER_TAG | (closure as u64 & POINTER_MASK));
    if let Err(why) = admitted(v) {
        trip(entry, format!("call of {why}"));
    }
}

/// The runner runtime's funnel check (`cteval_callee!`, runner archives
/// only): a runtime funnel is about to enter the body of `info`. While a
/// candidate init runs, the callee must be [`admitted`] whoever called the
/// funnel: compiled code, or a runtime entry (ToPrimitive, a getter run by a
/// read, an iteration builtin's callback) the link wrap cannot see. Reads
/// the static info only; a trip throws, so nothing the caller holds is used
/// after it.
#[cfg(perry_cteval_runner)]
#[inline(never)]
pub(crate) fn runner_callee(funnel: &'static str, info: &crate::closure::JsFunctionInfo) {
    if on() {
        if let Err(why) = admitted_info(info) {
            trip(funnel, format!("runtime call of {why}"));
        }
    }
}

macro_rules! value_call {
    ($entry:ident / $wrap:ident / $real:ident ($($x:ident),*)) => {
        gate!("C" fn $entry / $wrap / $real (closure: *const crate::closure::ClosureHeader, this: crate::closure::JsThis $(, $x: f64)*) -> f64, call {
            if on() {
                // Reads the callee's info only: nothing allocates before the call.
                check_callee(stringify!($entry), closure);
            }
        });
    };
}

value_call!(js_closure_call0 / __wrap_js_closure_call0 / __real_js_closure_call0());
value_call!(js_closure_call1 / __wrap_js_closure_call1 / __real_js_closure_call1(a0));
value_call!(js_closure_call3 / __wrap_js_closure_call3 / __real_js_closure_call3(a0, a1, a2));
