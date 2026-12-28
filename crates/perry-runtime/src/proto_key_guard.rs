//! The prototype-pollution guard (DECISIONS 217, owner 2026-12-13, lane OPT2).
//!
//! A program compiled without `--allow-computed-proto-writes` was analysed
//! assuming that a property write whose key is not the source literal
//! `__proto__` (a computed key `o[k] = v`, a for-in or `Object.assign` copy,
//! `Reflect.set`) never has the key `"__proto__"`. The compiled program checks
//! that at each such write and stops before the write when it does not hold.
//!
//! Three entries:
//! - [`js_proto_key_guard`]: codegen calls it on the evaluated key of a
//!   computed [[Set]] (`expr/proto_key_guard.rs`). Emitted only under the
//!   assumption, so it checks unconditionally.
//! - [`js_proto_key_guard_arm`]: `main` arms the guard of the runtime's own
//!   [[Set]] funnels (`Object.assign`'s Set arm, `Reflect.set`, an object key
//!   after ToPropertyKey) under the same assumption.
//! - [`armed_check`]: those funnels, for a key they hold as a property key.
//!
//! Defines (`{[k]: v}`, spread/rest, `defineProperty`, `JSON.parse`,
//! `Object.fromEntries`) create an own `"__proto__"` data property as in Node
//! and are not checked.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

static ARMED: AtomicBool = AtomicBool::new(false);

/// `main` of a program compiled under the assumption (no flag).
#[unsafe(no_mangle)]
pub extern "C" fn js_proto_key_guard_arm() {
    ARMED.store(true, Relaxed);
}

/// Is `key` (a NaN-boxed value) the string `"__proto__"`? A short string
/// holds at most `SHORT_STRING_MAX_LEN` (5) bytes, so only a heap or a growing
/// string can spell it: its tag, then its length, then its bytes. GC leaf.
#[inline]
pub(crate) fn key_is_proto(key: f64) -> bool {
    let bits = key.to_bits();
    if !crate::value::is_heap_string_bits(bits) {
        return crate::string::growing::view(bits).is_some_and(|(data, len, _)| {
            // SAFETY: the bytes live until the next allocation.
            unsafe { std::slice::from_raw_parts(data, len as usize) == b"__proto__" }
        });
    }
    let ptr = (bits & crate::value::POINTER_MASK) as *const crate::StringHeader;
    if ptr.is_null() {
        return false;
    }
    // SAFETY: a STRING_TAG word names a live heap string header whose
    // payload follows it (`string::StringHeader` ABI pin).
    unsafe {
        if (*ptr).utf16_len != 9 || (*ptr).byte_len != 9 {
            return false;
        }
        let data = (ptr as *const u8).add(std::mem::size_of::<crate::StringHeader>());
        std::slice::from_raw_parts(data, 9) == b"__proto__"
    }
}

crate::cteval!(pure);
/// A computed [[Set]]'s evaluated key (codegen). Returns nothing; stops the
/// program when the key is `"__proto__"`. GC leaf.
#[unsafe(no_mangle)]
pub extern "C" fn js_proto_key_guard(key: f64) {
    if key_is_proto(key) {
        stop("a computed property key evaluated to \"__proto__\" in an assignment");
    }
}

/// A runtime [[Set]] funnel's property key, checked when `main` armed the
/// guard. GC leaf.
#[inline]
pub(crate) fn armed_check(key: f64, what: &'static str) {
    if key_is_proto(key) && ARMED.load(Relaxed) {
        stop(what);
    }
}

/// The exit status of the stop (`EX_SOFTWARE`).
pub(crate) const STOP_EXIT_CODE: i32 = 70;

/// The stop: the compile assumption does not hold for this run. Like the
/// family-never arm (`family_never.rs`) it is no JavaScript exception (no
/// `catch` can continue a run the facts do not describe); unlike a panic it
/// ends with a message and a status a test can expect: stderr, then the exit
/// path of Node's fatal errors without `exit` listeners, status 70.
#[cold]
#[inline(never)]
fn stop(what: &'static str) -> ! {
    eprintln!(
        "perry: {what}: a write to \"__proto__\" through a computed or copied key is disabled \
         (prototype-pollution guard; this program was compiled assuming such a key is never \
         \"__proto__\"). Use obj.__proto__ = v or Object.setPrototypeOf, or recompile with \
         --allow-computed-proto-writes (PERRY_ALLOW_COMPUTED_PROTO_WRITES=1)"
    );
    crate::process::exit_without_exit_listeners(STOP_EXIT_CODE)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heap(s: &str) -> f64 {
        let p = crate::string::js_string_from_bytes(s.as_ptr(), s.len() as u32);
        crate::value::js_nanbox_string(p as i64)
    }

    #[test]
    fn only_the_exact_heap_string_is_the_proto_key() {
        crate::test_support::isolated_test(|| {
            assert!(key_is_proto(heap("__proto__")));
            assert!(!key_is_proto(heap("__proto_x")));
            assert!(!key_is_proto(heap("__proto__ ")));
            assert!(!key_is_proto(heap("proto")));
            assert!(!key_is_proto(1.0));
            assert!(!key_is_proto(f64::from_bits(crate::value::TAG_UNDEFINED)));
        });
    }

    #[test]
    fn an_unarmed_funnel_does_not_stop() {
        crate::test_support::isolated_test(|| {
            armed_check(heap("__proto__"), "test");
        });
    }
}
