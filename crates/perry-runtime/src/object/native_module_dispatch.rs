//! Dispatch table for native module method calls that escape into the runtime tower from
//! `js_native_call_method`.
//!
//! Split out of `object/mod.rs` (issue #1103). Pure relocation — no
//! logic changes.

use super::*;

/// #3712: coerce a NaN-boxed value to an owned UTF-8 `String`, matching the
/// `${val}` coercion Node applies before building HTTP error messages.
unsafe fn http_value_to_owned_string(v: f64) -> String {
    let ptr = crate::value::js_jsvalue_to_string(v);
    if ptr.is_null() {
        return String::new();
    }
    let len = (*ptr).byte_len as usize;
    let data = (ptr as *const u8).add(std::mem::size_of::<crate::StringHeader>());
    String::from_utf8_lossy(std::slice::from_raw_parts(data, len)).into_owned()
}

/// #3712: read the raw bytes of a string value, or `None` if it is not a
/// string. `js_string_materialize_to_heap` returns null for non-strings (no
/// coercion) and handles SSO short strings, so a genuine empty string yields
/// `Some([])` while a number/object/undefined yields `None`.
unsafe fn http_string_bytes(v: f64) -> Option<Vec<u8>> {
    let ptr = crate::string::js_string_materialize_to_heap(v);
    if ptr.is_null() {
        return None;
    }
    let len = (*ptr).byte_len as usize;
    let data = (ptr as *const u8).add(std::mem::size_of::<crate::StringHeader>());
    Some(std::slice::from_raw_parts(data, len).to_vec())
}

/// Node's HTTP token char set (lib/_http_common `tokenRegExp`):
/// `^[\^_`a-zA-Z\-0-9!#$%&'*+.|~]+$`.
fn http_is_token_byte(b: u8) -> bool {
    matches!(b,
        b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9'
        | b'!' | b'#' | b'$' | b'%' | b'&' | b'\'' | b'*'
        | b'+' | b'-' | b'.' | b'^' | b'_' | b'`' | b'|' | b'~')
}

/// #3712: `http.validateHeaderName(name[, label])`. Throws
/// `TypeError [ERR_INVALID_HTTP_TOKEN]` for a non-string / empty / non-token
/// name; otherwise returns undefined.
///
/// Exposed as a `#[unsafe(no_mangle)]` extern so codegen's static dispatch table can
/// emit a direct call for `http.validateHeaderName(...)`; the bound-closure
/// value form routes here too via `dispatch_native_module_method`.
///
/// # Safety
/// `name`/`label` are NaN-boxed `JSValue` bits.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_http_validate_header_name(name: f64, label: f64) -> f64 {
    let valid = match http_string_bytes(name) {
        Some(bytes) => !bytes.is_empty() && bytes.iter().all(|&b| http_is_token_byte(b)),
        None => false,
    };
    if valid {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    // `label || 'Header name'` — fall back to the default for any falsy /
    // non-string label.
    let label_str = match http_string_bytes(label) {
        Some(bytes) if !bytes.is_empty() => String::from_utf8_lossy(&bytes).into_owned(),
        _ => "Header name".to_string(),
    };
    let display = http_value_to_owned_string(name);
    let message = format!("{label_str} must be a valid HTTP token [\"{display}\"]");
    crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_HTTP_TOKEN")
}

/// #3712: `http.validateHeaderValue(name, value)`. Throws
/// `TypeError [ERR_HTTP_INVALID_HEADER_VALUE]` for an undefined value and
/// `TypeError [ERR_INVALID_CHAR]` for invalid header characters; otherwise
/// returns undefined.
///
/// # Safety
/// `name`/`value` are NaN-boxed `JSValue` bits.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_http_validate_header_value(name: f64, value: f64) -> f64 {
    if value.to_bits() == crate::value::TAG_UNDEFINED {
        let name_disp = http_value_to_owned_string(name);
        let message = format!("Invalid value \"undefined\" for header \"{name_disp}\"");
        crate::fs::validate::throw_type_error_with_code(&message, "ERR_HTTP_INVALID_HEADER_VALUE");
    }
    // Node coerces the value to a string, then rejects control chars outside
    // the `\t`, `\x20-\x7e`, `\x80-\xff` ranges (lib/_http_common
    // `headerCharRegex`). Multi-byte UTF-8 bytes are all >= 0x80, so allowed.
    let value_str = http_value_to_owned_string(value);
    let has_invalid = value_str
        .as_bytes()
        .iter()
        .any(|&b| (b < 0x20 && b != b'\t') || b == 0x7f);
    if has_invalid {
        let name_disp = http_value_to_owned_string(name);
        let message = format!("Invalid character in header content [\"{name_disp}\"]");
        crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_CHAR");
    }
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// #3712: `http.setMaxIdleHTTPParsers(max)` / `http.setGlobalProxyFromEnv(...)`
/// — deterministic no-ops returning undefined (Perry has no shared parser pool
/// or env-driven proxy state). Exposed for the static dispatch table.
#[unsafe(no_mangle)]
pub extern "C" fn js_http_setter_noop(_value: f64) -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

#[unsafe(no_mangle)]
pub extern "C" fn js_http_connection_listener_noop(_socket: f64) -> f64 {
    f64::from_bits(crate::value::TAG_UNDEFINED)
}

/// Dispatch a method call on a native module namespace object.
/// Extracts the module name from the object and dispatches to the appropriate
/// runtime function based on (module_name, method_name).
///
/// Per-call marshalling context shared by every `nm_dispatch_<module>` fn.
pub(crate) struct NmCtx {
    pub obj: *const ObjectHeader,
    pub args_ptr: *const f64,
    pub args_len: usize,
    pub assert_skip_prototype: bool,
}

/// General (non-path) marshalling closures from the old prologue. Identifiers are
/// passed in so the `let` bindings carry call-site hygiene (visible to the arms).
macro_rules! nm_general_closures {
    ($obj:ident, $args_ptr:ident, $args_len:ident, $arg:ident, $i32_arg:ident, $bool_to_f64:ident, $str_to_f64:ident, $pack_args:ident, $pack_args_from:ident, $bool_tag:ident, $ptr_addr:ident, $optional_ptr_addr:ident, $_arg_event_ptr:ident, $arg_bits:ident, $_arg_closure_ptr:ident, $ptr_to_f64:ident, $typed_kind:ident) => {
        let $arg = |n: usize| -> f64 {
            if n < $args_len && !$args_ptr.is_null() {
                *$args_ptr.add(n)
            } else {
                f64::from_bits(JSValue::undefined().bits())
            }
        };
        let $i32_arg = |n: usize| -> i32 {
            let v = $arg(n);
            if v.is_nan() || v.is_infinite() {
                0
            } else {
                v as i32
            }
        };
        let $bool_to_f64 = |v: i32| -> f64 {
            if v != 0 {
                f64::from_bits(0x7FFC_0000_0000_0004) // TAG_TRUE
            } else {
                f64::from_bits(0x7FFC_0000_0000_0003) // TAG_FALSE
            }
        };
        let $str_to_f64 = |ptr: *mut crate::StringHeader| -> f64 {
            f64::from_bits(JSValue::string_ptr(ptr).bits())
        };
        let $pack_args = || -> *mut crate::array::ArrayHeader {
            let mut arr = crate::array::js_array_alloc($args_len as u32);
            for i in 0..$args_len {
                arr = crate::array::js_array_push_f64(arr, $arg(i));
            }
            arr
        };
        let $pack_args_from = |start: usize| -> *mut crate::array::ArrayHeader {
            let len = $args_len.saturating_sub(start);
            let mut arr = crate::array::js_array_alloc(len as u32);
            for i in start..$args_len {
                arr = crate::array::js_array_push_f64(arr, $arg(i));
            }
            arr
        };
        let $bool_tag = |v: bool| -> f64 {
            if v {
                f64::from_bits(0x7FFC_0000_0000_0004)
            } else {
                f64::from_bits(0x7FFC_0000_0000_0003)
            }
        };
        let $ptr_addr = |v: f64| -> usize {
            let bits = v.to_bits();
            if (bits >> 48) >= 0x7FF8 {
                (bits & 0x0000_FFFF_FFFF_FFFF) as usize
            } else {
                bits as usize
            }
        };
        let $optional_ptr_addr = |v: f64| -> usize {
            let value = JSValue::from_bits(v.to_bits());
            if value.is_undefined() || value.is_null() {
                0
            } else {
                $ptr_addr(v)
            }
        };
        let $_arg_event_ptr = |n: usize| -> *const crate::StringHeader {
            crate::value::js_get_string_pointer_unified($arg(n)) as *const crate::StringHeader
        };
        let $arg_bits = |n: usize| -> i64 { $arg(n).to_bits() as i64 };
        let $_arg_closure_ptr = |n: usize| -> *const crate::closure::ClosureHeader {
            if n >= $args_len {
                return std::ptr::null();
            }
            let v = $arg(n);
            let jsv = JSValue::from_bits(v.to_bits());
            if jsv.is_undefined() || jsv.is_null() {
                std::ptr::null()
            } else {
                $ptr_addr(v) as *const crate::closure::ClosureHeader
            }
        };
        let $ptr_to_f64 = |ptr: *const u8| -> f64 { f64::from_bits(JSValue::pointer(ptr).bits()) };
        let $typed_kind = |v: f64| -> Option<u8> {
            let addr = $ptr_addr(v);
            if crate::buffer::is_uint8array_buffer(addr) {
                Some(crate::typedarray_hook_slots::KIND_UINT8)
            } else {
                crate::typedarray_hook_slots::lookup_typed_array_kind(addr)
            }
        };
        let _ = (
            &$arg,
            &$i32_arg,
            &$bool_to_f64,
            &$str_to_f64,
            &$pack_args,
            &$pack_args_from,
            &$bool_tag,
            &$ptr_addr,
            &$optional_ptr_addr,
            &$_arg_event_ptr,
            &$arg_bits,
            &$_arg_closure_ptr,
            &$ptr_to_f64,
            &$typed_kind,
        );
    };
}

/// Normalize the name stored on a native-module namespace object to the name the
/// per-module dispatch buckets are registered under, plus assert's
/// skip-prototype flag.
///
/// Split out of `dispatch_native_module_method` so the `<mod>.default` coverage
/// is unit-testable against `cjs_default_base_module` — the same table the
/// property-READ path (`bound_native_callable_export_value`) normalizes
/// through. See `cjs_default_dispatch_names_resolve_to_a_bucket`.
pub(crate) fn normalize_dispatch_module_name(module_name: &str) -> (&str, bool) {
    match module_name {
        "assert.instance" => ("assert", false),
        "assert.instance.skip" => ("assert", true),
        "assert/strict.instance" => ("assert/strict", false),
        "assert/strict.instance.skip" => ("assert/strict", true),
        "path/posix" => ("path.posix", false),
        "path/win32" => ("path.win32", false),
        "async_hooks.default" => ("async_hooks", false),
        // #3687: cluster default-import method calls (`cluster.fork()`,
        // `cluster.emit(...)`) dispatch against the base `cluster` arms.
        "cluster.default" => ("cluster", false),
        // `createRequire(...)("node:ffi")` exposes the CJS default namespace.
        // Keep method calls on that namespace on node:ffi's compatibility path.
        "ffi.default" => ("ffi", false),
        // #6563: `(await import("node-pty")).default.spawn(...)` — the CJS
        // interop shape esbuild-bundled consumers produce.
        "node-pty.default" => ("node-pty", false),
        "os.default" => ("os", false),
        "path.default" => ("path", false),
        "path.posix.default" => ("path.posix", false),
        "path.win32.default" => ("path.win32", false),
        "process.default" => ("process", false),
        "querystring.default" => ("querystring", false),
        "url.default" => ("url", false),
        "util.default" => ("util", false),
        "vm.default" => ("vm", false),
        // #3987-adjacent: `process.getBuiltinModule("punycode")` returns the
        // CJS-default namespace (`punycode.default`); without this alias its
        // method calls dispatched as `("punycode.default", "decode")` — which
        // has no arm — and returned `undefined`. The base `("punycode", …)`
        // arms below already implement decode/encode/toASCII/toUnicode.
        "punycode.default" => ("punycode", false),
        // #9485: every REMAINING `<mod>.default` CJS namespace normalizes
        // through the one canonical table the property-read path already uses
        // (`cjs_default_base_module`, shared with
        // `bound_native_callable_export_value`). The hand-maintained arms above
        // had drifted from it — `child_process.default`, `constants.default`,
        // `dns.default`, `dns/promises.default`, `inspector.default`,
        // `inspector/promises.default`, `module.default`, `repl.default`,
        // `sea.default` and `wasi.default` were all missing — so a METHOD CALL
        // on the namespace `const cp = require('child_process')` produces
        // (`cp.spawn(...)`, `cp['spawn'](...)`) reached
        // `nm_dispatch_lookup("child_process.default")`, found no bucket, and
        // returned `undefined` WITHOUT spawning. The two-step forms
        // (`const f = cp.spawn; f(...)`, `cp.spawn.call(...)`) always worked,
        // because the property-read path normalizes through the canonical
        // table — which is exactly the asymmetry that made cross-spawn (and
        // therefore claude-code's MCP stdio client) fail silently.
        other => match cjs_default_base_module(other) {
            Some(base) => (base, false),
            None => (other, false),
        },
    }
}

/// Thin router — extract+normalize the module name, dispatch via the per-module
/// registry. Names no bucket fn, so unused modules dead-strip.
pub(crate) unsafe fn dispatch_native_module_method(
    obj: *const ObjectHeader,
    method_name: &str,
    args_ptr: *const f64,
    args_len: usize,
) -> f64 {
    super::class_handles::handle_method_result(run_native_module_method(
        obj,
        method_name,
        args_ptr,
        args_len,
    ))
}

/// [`dispatch_native_module_method`] that answers `HANDLE_METHOD_NOT_RUN` when
/// no arm ran the name.
pub(crate) unsafe fn run_native_module_method(
    obj: *const ObjectHeader,
    method_name: &str,
    args_ptr: *const f64,
    args_len: usize,
) -> f64 {
    match super::native_module::global_hooks::DISPATCH.get() {
        Some(dispatch) => dispatch(obj, method_name, args_ptr, args_len),
        None => NOT_RUN,
    }
}

/// What a dispatch function answers for a name it has no arm for.
const NOT_RUN: f64 = f64::from_bits(perry_abi::HANDLE_METHOD_NOT_RUN);

/// The `result` of a dispatcher that takes every name of its module and gives
/// `undefined` for one it does not know: that answer does not say a method ran.
fn forwarded(result: f64) -> f64 {
    if result.to_bits() == crate::value::TAG_UNDEFINED {
        NOT_RUN
    } else {
        result
    }
}

pub(crate) unsafe fn installed_dispatch(
    obj: *const ObjectHeader,
    method_name: &str,
    args_ptr: *const f64,
    args_len: usize,
) -> f64 {
    // Extract the module name from field 0 of the namespace object
    let module_field = js_object_get_field(obj as *mut _, 0);
    let module_name = if module_field.is_string() {
        let str_ptr = module_field.as_string_ptr();
        let len = (*str_ptr).byte_len as usize;
        let data = (str_ptr as *const u8).add(std::mem::size_of::<crate::StringHeader>());
        std::str::from_utf8(std::slice::from_raw_parts(data, len)).unwrap_or("")
    } else {
        ""
    };
    let (module_name, assert_skip_prototype) = normalize_dispatch_module_name(module_name);
    if let Some(value) = super::native_module::call_minted_native_export(
        module_name,
        method_name,
        crate::value::js_nanbox_pointer(obj as i64),
        args_ptr,
        args_len,
    ) {
        return value;
    }
    if let Some(value) =
        super::native_module::call_package_export(module_name, method_name, args_ptr, args_len)
    {
        return value;
    }
    // A module the submodule registry implements (`stream/promises`,
    // `timers/promises`, `stream/web`, ...) has no dispatch bucket: a direct
    // method call on its module value runs the registry's export, the same
    // function the property read resolves to.
    if let Some(callable) =
        crate::node_submodules::registry_backed_module_callable(module_name, method_name)
    {
        return crate::closure::js_native_call_value(
            callable,
            crate::closure::plain_call_receiver(),
            args_ptr,
            args_len,
        );
    }
    let ctx = NmCtx {
        obj,
        args_ptr,
        args_len,
        assert_skip_prototype,
    };
    match super::native_module_registry::nm_dispatch_lookup(module_name) {
        Some(f) => f(&ctx, module_name, method_name),
        // The runtime creates the global `crypto` object itself, so a program
        // that never names the crypto module never installs its bucket (#13313).
        None if module_name == "crypto.webcrypto"
            && method_name == "getRandomValues"
            && args_len >= 1 =>
        {
            let undefined = f64::from_bits(crate::value::TAG_UNDEFINED);
            super::native_module_crypto_random::random_fill_sync(*args_ptr, undefined, undefined)
        }
        // The same for the rest of the runtime-created `globalThis.crypto`:
        // `crypto.subtle.digest(...)` / `crypto.randomUUID()` on the global
        // before any `node:crypto` namespace site ran found no bucket and
        // threw "crypto.subtle.digest is not supported". Both buckets arms
        // only forward to the dispatchers perry-stdlib registers at start-up,
        // so forward here too (a program without the stdlib has none: the
        // throw below stays).
        None if matches!(module_name, "crypto.subtle" | "crypto.webcrypto")
            && !global_crypto_dispatcher(module_name).is_null() =>
        {
            let dispatch: unsafe extern "C" fn(*const u8, usize, *const f64, usize) -> f64 =
                std::mem::transmute(global_crypto_dispatcher(module_name));
            forwarded(dispatch(
                method_name.as_ptr(),
                method_name.len(),
                args_ptr,
                args_len,
            ))
        }
        // No bucket and no registry export: answering `undefined` hid a missing
        // implementation behind a call that appeared to succeed.
        None => crate::collection_iter::throw_type_error(&format!(
            "{module_name}.{method_name} is not supported"
        )),
    }
}

/// Capture count of a [`crate::closure::BOUND_NATIVE_EXPORT_INFO`] closure.
pub(crate) const BOUND_EXPORT_CAPTURES: u32 = 6;

/// Fill the target captures of a fresh bound export of namespace `module`.
///
/// # Safety
/// `closure` is a fresh closure of [`BOUND_EXPORT_CAPTURES`] captures.
pub(crate) unsafe fn set_bound_export_target(
    closure: *mut crate::closure::ClosureHeader,
    module: &str,
) {
    let module = super::native_module::normalize_native_module_alias(module);
    let (bucket, skip_prototype) = normalize_dispatch_module_name(module);
    let target = (!skip_prototype)
        .then(|| super::native_module_registry::nm_dispatch_lookup(bucket))
        .flatten()
        .map_or(0, |dispatch| dispatch as usize);
    // Lives as long as the program, like the export's method name.
    let bucket: &'static [u8] = bucket.as_bytes().to_vec().leak();
    crate::closure::closure_set_capture_word(closure, 3, target as i64);
    crate::closure::closure_set_capture_word(closure, 4, bucket.as_ptr() as i64);
    crate::closure::closure_set_capture_word(closure, 5, bucket.len() as i64);
}

/// Call a native module's function value: the member it was minted for,
/// whatever the namespace holds by now. A closure without the target captures
/// (a constructor, a method of an instance) finds its bucket by the module's
/// name.
///
/// # Safety
/// `closure` is a live closure of [`crate::closure::BOUND_NATIVE_EXPORT_INFO`]
/// or [`crate::closure::BOUND_NATIVE_CONSTRUCTOR_INFO`].
pub(crate) unsafe fn call_bound_native_export(
    closure: *const crate::closure::ClosureHeader,
    args: &[f64],
) -> f64 {
    let word = |index| crate::closure::js_closure_get_capture_ptr(closure, index) as usize;
    let text = |index| {
        std::str::from_utf8_unchecked(std::slice::from_raw_parts(
            word(index) as *const u8,
            word(index + 1),
        ))
    };
    let namespace = crate::closure::js_closure_get_capture_f64(closure, 0);
    let obj = crate::value::js_nanbox_get_pointer(namespace) as *const ObjectHeader;
    let method = text(1);
    let resolved =
        crate::closure::real_capture_count((*closure).capture_count) == BOUND_EXPORT_CAPTURES;
    let target = if resolved { word(3) } else { 0 };
    super::native_module::with_native_arguments(args.as_ptr(), args.len(), |args_ptr| {
        if target == 0 {
            return dispatch_native_module_method(obj, method, args_ptr, args.len());
        }
        // SAFETY: `set_bound_export_target` stored a bucket's dispatch function.
        let dispatch =
            std::mem::transmute::<usize, super::native_module_registry::NmDispatchFn>(target);
        let ctx = NmCtx {
            obj,
            args_ptr,
            args_len: args.len(),
            assert_skip_prototype: false,
        };
        super::class_handles::handle_method_result(dispatch(&ctx, text(4), method))
    })
}

/// The perry-stdlib dispatcher the crypto bucket forwards `module_name`'s
/// methods to (`nm_dispatch_crypto`): WebCrypto for `crypto.subtle`, node
/// crypto for `crypto.webcrypto`. Null when the stdlib is not linked.
fn global_crypto_dispatcher(module_name: &str) -> *mut () {
    let slot = if module_name == "crypto.subtle" {
        &crate::value::JS_NATIVE_WEBCRYPTO_DISPATCH
    } else {
        &crate::value::JS_NATIVE_CRYPTO_DISPATCH
    };
    slot.load(std::sync::atomic::Ordering::SeqCst)
}

// ── per-module dispatch buckets, split out for file-size (pure relocation) ──
// The `nm_general_closures!` macro defined above is in textual scope for these
// child modules because they are declared AFTER the `macro_rules!` definition.
mod dispatch_a_c;
mod dispatch_d_i;
mod dispatch_m_p;
mod dispatch_q_u;
mod dispatch_util;
mod dispatch_v_z;
mod missing_provider;
pub(crate) mod worker_environment;

pub(crate) use dispatch_a_c::{
    nm_ctor_crypto, nm_dispatch_assert, nm_dispatch_async_hooks, nm_dispatch_bigint,
    nm_dispatch_buffer, nm_dispatch_bun, nm_dispatch_bun_ffi, nm_dispatch_child_process,
    nm_dispatch_cluster, nm_dispatch_console, nm_dispatch_crypto,
};
pub(crate) use dispatch_d_i::{
    nm_dispatch_dgram, nm_dispatch_dns, nm_dispatch_domain, nm_dispatch_events, nm_dispatch_fs,
    nm_dispatch_http, nm_dispatch_inspector,
};
pub(crate) use dispatch_m_p::net_provider_call;
pub(crate) use dispatch_m_p::{
    js_net_subclass_init, net_init_receiver, nm_ctor_net, nm_dispatch_module, nm_dispatch_net,
    nm_dispatch_node_pty, nm_dispatch_os, nm_dispatch_path, nm_dispatch_perf, nm_dispatch_process,
};
pub(crate) use dispatch_q_u::{
    nm_dispatch_punycode, nm_dispatch_querystring, nm_dispatch_readline, nm_dispatch_repl,
    nm_dispatch_sea, nm_dispatch_sqlite, nm_dispatch_stream, nm_dispatch_timers, nm_dispatch_tls,
    nm_dispatch_tty, nm_dispatch_url,
};
pub(crate) use dispatch_util::nm_dispatch_util;
pub(crate) use dispatch_v_z::{nm_dispatch_v8, nm_dispatch_vm, nm_dispatch_wasi, nm_dispatch_zlib};
use missing_provider::missing_export;
pub(crate) use missing_provider::missing_provider;

#[cfg(test)]
mod cjs_default_dispatch_tests {
    use super::*;

    /// Every `<mod>.default` namespace name `cjs_default_base_module` knows.
    /// Kept spelled out so ADDING a row there without teaching the method-call
    /// router about it is a test failure rather than a silent `undefined`.
    const CJS_DEFAULT_NAMESPACES: &[&str] = &[
        "async_hooks.default",
        "child_process.default",
        "cluster.default",
        "constants.default",
        "dgram.default",
        "dns.default",
        "dns/promises.default",
        "ffi.default",
        "inspector.default",
        "inspector/promises.default",
        "module.default",
        "node-pty.default",
        "os.default",
        "path.default",
        "path.posix.default",
        "path.win32.default",
        "perf_hooks.default",
        "process.default",
        "punycode.default",
        "querystring.default",
        "repl.default",
        "sea.default",
        "sqlite.default",
        "url.default",
        "util.default",
        "wasi.default",
    ];

    /// #9485: the method-CALL router must normalize a `<mod>.default` namespace
    /// name exactly the way the property-READ path
    /// (`bound_native_callable_export_value` → `cjs_default_base_module`) does.
    /// The router used to carry its own hand-maintained list, and it had
    /// drifted: `child_process.default` was missing, so
    /// `require('child_process').spawn(...)` — cross-spawn's exact shape, and
    /// therefore the MCP SDK's stdio client — dispatched under a name with no
    /// bucket and returned `undefined` WITHOUT SPAWNING, while
    /// `const f = cp.spawn; f(...)` worked.
    #[test]
    fn cjs_default_names_normalize_like_the_property_read_path() {
        for name in CJS_DEFAULT_NAMESPACES {
            let canonical = cjs_default_base_module(name).unwrap_or_else(|| {
                panic!("{name} is not in cjs_default_base_module — update this list")
            });
            let (dispatched, skip_prototype) = normalize_dispatch_module_name(name);
            assert_eq!(
                dispatched, canonical,
                "method-call dispatch for `{name}` normalizes to `{dispatched}` but the \
                 property-read path resolves it to `{canonical}`"
            );
            assert!(
                !skip_prototype,
                "`{name}` is a CJS-default namespace, not an assert instance"
            );
        }
    }

    /// The consequence of the drift, stated directly: a `<mod>.default` name
    /// must reach the SAME dispatch bucket its base module reaches. Modules
    /// with no bucket at all (data-only namespaces such as `constants`) are
    /// skipped — they have no methods to dispatch.
    #[test]
    fn cjs_default_names_reach_the_same_dispatch_bucket_as_the_base_module() {
        use crate::object::native_module_registry::nm_dispatch_lookup;
        let mut checked = 0usize;
        for name in CJS_DEFAULT_NAMESPACES {
            let base = cjs_default_base_module(name).expect("listed above");
            if nm_dispatch_lookup(base).is_none() {
                continue;
            }
            let (dispatched, _) = normalize_dispatch_module_name(name);
            assert!(
                nm_dispatch_lookup(dispatched).is_some(),
                "`{name}` normalizes to `{dispatched}`, which has no dispatch bucket — a \
                 method call on that namespace would silently return undefined"
            );
            checked += 1;
        }
        // Positive control: the loop must actually have asserted something.
        assert!(
            checked >= 15,
            "expected most CJS-default namespaces to have a dispatch bucket, checked {checked}"
        );
    }

    /// #9500: the spelled-out list above IS the shared table
    /// (`perry_dispatch::CJS_DEFAULT_NAMESPACE_MODULES`), in both directions —
    /// so a row added there is exercised by the two tests above, and a row
    /// listed here that the table dropped is a failure rather than a stale name.
    #[test]
    fn spelled_out_list_matches_the_shared_table() {
        let mut listed: Vec<&str> = CJS_DEFAULT_NAMESPACES.to_vec();
        let mut table: Vec<&str> = perry_dispatch::CJS_DEFAULT_NAMESPACE_MODULES
            .iter()
            .map(|(_, name)| *name)
            .collect();
        listed.sort_unstable();
        table.sort_unstable();
        assert_eq!(
            listed, table,
            "CJS_DEFAULT_NAMESPACES and perry_dispatch::CJS_DEFAULT_NAMESPACE_MODULES differ"
        );
    }

    /// The exact regression, pinned by name.
    #[test]
    fn child_process_default_dispatches_as_child_process() {
        assert_eq!(
            normalize_dispatch_module_name("child_process.default"),
            ("child_process", false)
        );
        assert_eq!(
            normalize_dispatch_module_name("dns.default"),
            ("dns", false)
        );
        assert_eq!(
            normalize_dispatch_module_name("module.default"),
            ("module", false)
        );
    }
}

#[cfg(test)]
mod registry_backed_dispatch_tests {
    use super::*;
    use crate::object::native_module_registry::nm_dispatch_lookup;

    /// One callable export per registry-backed module id.
    const REGISTRY_BACKED: &[(&str, &str)] = &[
        ("fs/promises", "readFile"),
        ("timers/promises", "setTimeout"),
        ("readline/promises", "createInterface"),
        ("stream/promises", "pipeline"),
        ("stream/promises", "finished"),
        ("stream/consumers", "text"),
        ("stream/web", "ReadableStream"),
        ("diagnostics_channel", "hasSubscribers"),
        ("trace_events", "getEnabledCategories"),
    ];

    /// These modules answer `undefined` from the bucket registry: the exports
    /// live in the submodule registry, so every route that reaches a callable
    /// export must resolve it there instead of minting a bound closure that
    /// dispatches to no bucket.
    #[test]
    fn registry_backed_modules_have_no_dispatch_bucket() {
        for (module, _) in REGISTRY_BACKED {
            assert!(
                nm_dispatch_lookup(module).is_none(),
                "{module} gained a dispatch bucket: drop it from registry_backed_module_key"
            );
        }
    }

    #[test]
    fn property_reads_resolve_to_the_registry_export() {
        for (module, name) in REGISTRY_BACKED {
            let expected = crate::node_submodules::registry_backed_module_callable(module, name)
                .unwrap_or_else(|| panic!("{module}.{name} is not a registry callable"));
            for spelling in [module.to_string(), format!("node:{module}")] {
                let bound = bound_native_callable_export_value(&spelling, name);
                assert_eq!(
                    bound.to_bits(),
                    expected.to_bits(),
                    "{spelling}.{name} minted a different value than the registry export"
                );
            }
        }
    }

    #[test]
    fn method_calls_run_the_registry_export() {
        let module = "diagnostics_channel";
        let ns = js_create_native_module_namespace(module.as_ptr(), module.len());
        let obj = (ns.to_bits() & crate::value::POINTER_MASK) as *const ObjectHeader;
        let channel_name = crate::string::js_string_from_bytes(b"registry-dispatch".as_ptr(), 17);
        let arg = crate::value::js_nanbox_string(channel_name as i64);
        let result = unsafe { dispatch_native_module_method(obj, "hasSubscribers", &arg, 1) };
        assert_eq!(
            result.to_bits(),
            crate::value::TAG_FALSE,
            "hasSubscribers on a channel nobody subscribed to must be false, not undefined"
        );
    }
}
