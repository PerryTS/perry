//! Checked unboxing of dynamic-call callees.
//!
//! Split out of `dispatch.rs` to keep that module under the 2000-line cap.

use super::dispatch::throw_not_callable_named;

/// Unbox a dynamic-call callee to its closure pointer, throwing
/// `TypeError: value is not a function` when the value is not a heap
/// pointer.
///
/// Issue #5504: the call-emission path used to mask the callee's low 48
/// bits unconditionally and hand them to `js_closure_callN` as a
/// `*const ClosureHeader`. For a non-callable NUMBER whose mantissa's low
/// 48 bits happen to form an in-range address (e.g. `1e-8` →
/// `0x798E_E230_8C3A`), `get_valid_func_ptr`'s range check passed and the
/// subsequent `read_volatile(closure + 12)` dereferenced a wild pointer →
/// SIGSEGV. A range check alone cannot distinguish a real closure pointer
/// from a mantissa-derived address; only a tag check on the full
/// NaN-boxed value can, and it must happen BEFORE the low-48 mask. This
/// runs at the codegen unbox site where the original `f64` is still
/// available. A callable value (closure, bound method/function, native
/// handle) is always `POINTER_TAG`; numbers, strings, bigints, booleans,
/// null and undefined are not, and throw here.
///
/// `C-unwind` is required because `throw_not_callable` can raise a Perry
/// exception through the system unwinder to generated code's landing pad.
/// A plain `extern "C"` boundary turns that catchable throw into
/// `panic_cannot_unwind` and aborts the process.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn js_closure_unbox_callee_checked(callee: f64) -> i64 {
    js_closure_unbox_callee_checked_text(callee, std::ptr::null())
}

/// [`js_closure_unbox_callee_checked`] for a call site that names its callee:
/// `callee_text` is null or a static NUL-terminated string the
/// not-a-function TypeError prints (`f is not a function`).
#[unsafe(no_mangle)]
pub extern "C-unwind" fn js_closure_unbox_callee_checked_text(
    callee: f64,
    callee_text: *const std::ffi::c_char,
) -> i64 {
    let bits = callee.to_bits();
    if !matches!(
        bits & crate::value::TAG_MASK,
        crate::value::POINTER_TAG | crate::value::HANDLE_TAG
    ) {
        throw_not_callable_named(callee_text);
    }
    let ptr = (bits & crate::value::POINTER_MASK) as i64;
    if !callee_text.is_null() {
        super::dispatch::throw_unless_callable_named(
            ptr as *const super::ClosureHeader,
            callee_text,
        );
    }
    ptr
}

/// #6475: receiver-aware variant of [`js_closure_unbox_callee_checked`] for
/// the fused member-call lowering (`o.m(args)` compiled as property-get +
/// `js_closure_callN`). An object-literal method carries its `this` baked
/// into a reserved capture slot at construction time, and that slot WINS over
/// the `this` parameter codegen passes to the call — so a method
/// inherited through `Object.setPrototypeOf(obj, proto)` ran with `this`
/// bound to the PROTO literal instead of the receiver. `js_native_call_method`
/// (the by-name dispatcher) already rebinds via `clone_closure_rebind_this`;
/// this brings the fused path to parity. effect's Pipeable
/// (`TagClass.pipe(...)` in `HttpRouter.Tag`) resolved `pipe` off the Tag
/// prototype chain and composed against the wrong `this`, so
/// `HttpApiBuilder.group(...)` returned a curried function instead of a
/// Layer ("Not a valid effect: undefined" at web.ts startup).
///
/// `clone_closure_rebind_this` is a no-op for closures that don't capture
/// `this` (plain functions, arrows), so receiverless shapes and the common
/// own-method call (baked `this` == receiver) keep their exact behavior.
#[unsafe(no_mangle)]
pub extern "C-unwind" fn js_closure_unbox_callee_checked_rebind(callee: f64, receiver: f64) -> i64 {
    js_closure_unbox_callee_checked_rebind_text(callee, receiver, std::ptr::null())
}

/// [`js_closure_unbox_callee_checked_rebind`] for a call site that names its
/// callee: `callee_text` is null or a static NUL-terminated string the
/// not-a-function TypeError prints (`this.m is not a function`).
#[unsafe(no_mangle)]
pub extern "C-unwind" fn js_closure_unbox_callee_checked_rebind_text(
    callee: f64,
    receiver: f64,
    callee_text: *const std::ffi::c_char,
) -> i64 {
    let bits = callee.to_bits();
    if !matches!(
        bits & crate::value::TAG_MASK,
        crate::value::POINTER_TAG | crate::value::HANDLE_TAG
    ) {
        throw_not_callable_named(callee_text);
    }
    let rebound = crate::closure::clone_closure_rebind_this(bits, receiver);
    (rebound & crate::value::POINTER_MASK) as i64
}

/// Keepalive: generated code is the only caller (#6475).
#[cfg(feature = "keepalive-anchors")]
#[used(compiler)]
static KEEP_JS_CLOSURE_UNBOX_CALLEE_CHECKED_REBIND: extern "C-unwind" fn(f64, f64) -> i64 =
    js_closure_unbox_callee_checked_rebind;

// Compile-time ABI guards for both throw-capable generated-code boundaries.
const _: extern "C-unwind" fn(f64) -> i64 = js_closure_unbox_callee_checked;
const _: extern "C-unwind" fn(f64, f64) -> i64 = js_closure_unbox_callee_checked_rebind;
