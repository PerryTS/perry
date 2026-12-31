//! Closure-pointer validation: GC-forwarding resolution (`clean_closure_ptr`)
//! and the speculation-safe `get_valid_info` / `get_valid_func_ptr` gate.

use super::*;

/// Resolve a closure pointer through any GC forwarding stubs left behind by
/// copied-minor or evacuation. Generated code may still hold a raw closure
/// local across an explicit `gc()` call; the shadow root is rewritten, but the
/// local alloca is not. Following the stub here keeps dynamic function calls
/// coherent after closures move from the nursery.
#[inline(always)]
pub fn clean_closure_ptr(mut closure: *const ClosureHeader) -> *const ClosureHeader {
    for _ in 0..64 {
        let addr = closure as u64;
        if !(0x1000..0x0001_0000_0000_0000).contains(&addr) {
            return closure;
        }
        // #5976: never probe a small-handle id's header (see
        // `get_valid_func_ptr` below and `value::addr_class` for the band map).
        if crate::value::addr_class::is_handle_band(addr as usize) {
            return closure;
        }
        let header = unsafe {
            (closure as *const u8).sub(crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader
        };
        unsafe {
            // The kind is the GC type byte, which evacuation leaves intact
            // (it overwrites the first PAYLOAD word with the forwarding
            // address), so a from-space stub still reads as a closure here.
            if std::ptr::read_volatile(&(*header).obj_type) != crate::gc::GC_TYPE_CLOSURE
                || (*header).gc_flags & crate::gc::GC_FLAG_FORWARDED == 0
            {
                return closure;
            }
            let next = crate::gc::forwarding_address(header) as *const ClosureHeader;
            if next.is_null() || next == closure {
                return closure;
            }
            closure = next;
        }
    }
    closure
}

/// Validate a closure pointer and return its body's info if the closure is
/// valid (the bound-method / bound-function sentinel infos included).
///
/// Uses `read_volatile` for the GC type byte + `compiler_fence` to GUARANTEE
/// that the CLOSURE type byte is checked BEFORE the info word is ever read,
/// and that the optimizer cannot hoist that load above the check.
///
/// Background: `#[inline(never)]` on `is_valid_closure_ptr` was
/// insufficient — LLVM still speculatively hoisted the header-word load
/// before the kind check in the caller, so non-closure heap objects
/// (Box<JSValue>, BigInt structs) bypassed validation and their data ran as
/// code via `br x1` → SIGBUS.
///
/// Returns null if invalid (address out of range, not a live closure cell,
/// null info).
#[inline(always)]
pub fn get_valid_info(closure: *const ClosureHeader) -> *const crate::closure::JsFunctionInfo {
    // One unsigned compare: above the small-handle band and below the 48-bit
    // pointer payload. #5976: the band is rejected BEFORE the header kind
    // probe. Revocable-proxy ids, Web-Fetch/zlib/net handles and the generic
    // stdlib registry ids are all NaN-boxed `POINTER_TAG | <small id>`
    // values, not heap pointers — a real closure is always a GC allocation
    // above the band (`value::addr_class`), which also covers null and the
    // unmapped low pages.
    const FLOOR: u64 = crate::value::addr_class::HANDLE_BAND_MAX as u64;
    const _: () = assert!(FLOOR >= 0x1000);
    let addr = closure as u64;
    if addr.wrapping_sub(FLOOR) >= 0x0001_0000_0000_0000 - FLOOR {
        return std::ptr::null();
    }
    // The kind is the GC header's type byte (no payload magic): a live,
    // un-evacuated closure cell. The type and flag bytes are adjacent and read
    // as one halfword. Volatile + fence keep the info load below from being
    // hoisted above this check (the SIGBUS history above).
    let header = (addr as usize - crate::gc::GC_HEADER_SIZE) as *const crate::gc::GcHeader;
    const _: () = assert!(
        std::mem::offset_of!(crate::gc::GcHeader, gc_flags)
            == std::mem::offset_of!(crate::gc::GcHeader, obj_type) + 1
    );
    let [obj_type, gc_flags] = unsafe {
        std::ptr::read_volatile(std::ptr::addr_of!((*header).obj_type) as *const [u8; 2])
    };
    let checked = crate::gc::GcHeader {
        obj_type,
        gc_flags,
        _reserved: 0,
        size: 0,
    };
    if !crate::entry_contracts::Kind::Closure.holds_header(&checked) {
        return std::ptr::null();
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    closure_info_body(closure)
}

#[inline(always)]
fn closure_info_body(closure: *const ClosureHeader) -> *const crate::closure::JsFunctionInfo {
    unsafe { std::ptr::read_volatile(std::ptr::addr_of!((*closure).info)) }
}

crate::entry_contracts::kind_entry! {
    js_closure_info__Closure, Closure, fn(closure: *const ClosureHeader) -> *const crate::closure::JsFunctionInfo {
        closure_info_body(closure)
    }
}

/// Validate a closure pointer and return its body's code address — the
/// bound-method / bound-function sentinels included, which the dispatchers
/// route by value (#628, #2840) — or null.
#[inline(always)]
pub fn get_valid_func_ptr(closure: *const ClosureHeader) -> *const u8 {
    let info = get_valid_info(closure);
    if info.is_null() {
        return std::ptr::null();
    }
    unsafe { (*info).code }
}

/// The value behind a callee that [`get_valid_info`] rejected. A word with a
/// bit above the 48 of an address is the value itself with POINTER_TAG removed
/// by `xor`, as the call of a function-typed binding passes it. Any other is a
/// stripped payload; the pointer constructor boxes a raw Proxy id under
/// HANDLE_TAG.
fn rejected_callee(closure: *const ClosureHeader) -> f64 {
    let word = closure as u64;
    if word > crate::value::POINTER_MASK {
        return f64::from_bits(word ^ crate::value::POINTER_TAG);
    }
    crate::value::js_nanbox_pointer(closure as i64)
}

/// Last resort for a callee that [`get_valid_func_ptr`] rejected: it may be a
/// **Proxy of a function**, not a broken pointer. Route it through the Proxy
/// `[[Call]]` (apply trap, else forwarded to the target); otherwise throw
/// `TypeError: value is not a function` exactly as before.
///
/// #6320. The `js_closure_callN` entry points take a RAW `*const ClosureHeader`
/// — codegen has already stripped the NaN-box tag (`js_closure_unbox_callee_
/// checked`) — so a proxy callee arrives here as its bare registry id. The compiler emits a `ProxyApply` node only
/// when it can statically prove the callee is a proxy; a proxy read out of a
/// dynamically-typed slot (`const g = obj.m` / `arr[0]` / `map.get(k)`)
/// reaches this generic path with
/// no static hint, and `get_valid_func_ptr` correctly refuses to dereference the
/// id (#5976/#6321) — which turned the SIGSEGV into a spurious TypeError. Node
/// calls the proxy. Re-boxing the id and asking the proxy registry costs nothing
/// on the hot path: this runs only where the code used to throw unconditionally.
#[cold]
#[inline(never)]
pub fn dispatch_proxy_callee_or_throw(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    args: &[f64],
) -> f64 {
    dispatch_proxy_callee_or_throw_named(closure, this, args, std::ptr::null())
}

/// [`dispatch_proxy_callee_or_throw`] whose not-a-function TypeError names
/// the callee the call site wrote; `callee_text` is null or a static
/// NUL-terminated string, and null reads `value`.
#[cold]
#[inline(never)]
pub fn dispatch_proxy_callee_or_throw_named(
    closure: *const ClosureHeader,
    this: crate::closure::JsThis,
    args: &[f64],
    callee_text: *const std::ffi::c_char,
) -> f64 {
    let boxed = rejected_callee(closure);
    if crate::proxy_hooks::proxy_is_proxy(boxed) == 1 {
        return crate::proxy_hooks::call_proxy_value_with_this(boxed, this.as_f64(), args);
    }
    #[cfg(any(test, all(target_os = "wasi", target_env = "p1")))]
    if let Some(result) = unsafe {
        crate::web_ffi::members::call_page(boxed, this.as_f64(), args.as_ptr(), args.len(), false)
    } {
        return result;
    }
    if crate::object::is_function_prototype_object_value(boxed) {
        return f64::from_bits(crate::value::TAG_UNDEFINED);
    }
    throw_not_callable_named(callee_text)
}

/// Throw `<callee_text> is not a function` for a tagged callee that is
/// neither a live closure, a Proxy nor `Function.prototype`: the cases
/// [`dispatch_proxy_callee_or_throw`] would reject without a name. A site
/// that knows its callee text runs this before the call so the TypeError
/// names it; every callable shape falls through to the ordinary dispatch.
#[inline(always)]
pub fn throw_unless_callable_named(
    closure: *const ClosureHeader,
    callee_text: *const std::ffi::c_char,
) {
    if get_valid_info(clean_closure_ptr(closure)).is_null() {
        throw_if_not_proxy_or_function_prototype(closure, callee_text);
    }
}

#[cold]
#[inline(never)]
fn throw_if_not_proxy_or_function_prototype(
    closure: *const ClosureHeader,
    callee_text: *const std::ffi::c_char,
) {
    let boxed = rejected_callee(closure);
    #[cfg(any(test, all(target_os = "wasi", target_env = "p1")))]
    if crate::web_ffi::members::is_function(boxed) {
        return;
    }
    if crate::proxy_hooks::proxy_is_proxy(boxed) != 1
        && !crate::object::is_function_prototype_object_value(boxed)
    {
        throw_not_callable_named(callee_text);
    }
}
