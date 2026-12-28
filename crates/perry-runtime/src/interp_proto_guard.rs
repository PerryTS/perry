//! R-INTERP-NS (owner 2026-12-13): interpreted code (`eval`, `new Function`,
//! `vm`) replaces, deletes, redefines and relinks no built-in member of a
//! namespace holder (`Math`, `JSON`, `Reflect`, `Atomics`, `Intl`, a
//! constructor's statics), of the realm global, or of a built-in node module
//! namespace. It adds none to a built-in prototype, namespace or constructor
//! either, changes the `constructor` of none and relinks none (owner
//! 2026-12-28); the realm global and a node module's exports take new members.
//! The whole-program facts assume it.
//!
//! Two thread-local words say who writes, and neither spans a call into code
//! that is not the write itself, so compiled code is never taken for
//! interpreted code (a compiled callback a native runs for interpreted code
//! writes as compiled code):
//!
//! * [`INTERP_CALLEE`]: the function object the interpreter is calling right
//!   now (`dyn_eval::bridge::call_function`). A write-acting built-in
//!   (`Object.defineProperty`, `Reflect.set`, ...) takes it at its entry
//!   ([`take_interp_callee`]): equal to its own function object, the
//!   interpreter called it directly. Any other function sees a word that is
//!   not its own.
//! * [`INTERP_WRITE_TARGET`]: the holder an interpreted write is writing
//!   ([`interp_write_scope`]), set only around that write. The write funnels
//!   (`builtin_proto::note_sealed_write`, the native-module override store)
//!   refuse a protected member of exactly that holder. An accessor the write
//!   runs ([`suspend_write_target`]) writes as itself.
//!
//! Bit 0 of either word is [`ADDS_ONLY`]: interpreted code reaches the write
//! indirectly (`f.call(..)`, `f.bind(..)()`, `Reflect.apply`, a Proxy, the
//! receiver of `Reflect.set`). Such a write adds nothing, changes no
//! `constructor` and relinks nothing either, but the lock on replacing,
//! deleting and redefining other members covers direct writes only.
//!
//! Interpreted code entered from compiled code starts with both words clear
//! (`dyn_eval::interp_entry`), and a throw the interpreter catches clears
//! them (`dyn_eval::interp_restore`): at an interpreted statement no write or
//! call is in progress.

crate::perry_thread_local! {
    /// Bits of the function value the interpreter is calling (0: none).
    static INTERP_CALLEE: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// Address of the holder an interpreted write is writing (0: none).
    static INTERP_WRITE_TARGET: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(feature = "dyn-eval")]
pub(crate) fn scan_interp_guard_roots(visitor: &mut crate::gc::RuntimeRootVisitor<'_>) {
    // The collector recognizes object starts, so strip the mode before tracing either root.
    INTERP_CALLEE.with(|slot| {
        let bits = slot.get();
        let mut callee = bits & !(ADDS_ONLY as u64);
        if visitor.visit_nanbox_u64_slot(&mut callee) {
            slot.set(callee | (bits & ADDS_ONLY as u64));
        }
    });
    INTERP_WRITE_TARGET.with(|slot| {
        let bits = slot.get();
        let mut holder = bits & !ADDS_ONLY;
        if visitor.visit_usize_slot(&mut holder) {
            slot.set(holder_in_mode(holder, bits & ADDS_ONLY));
        }
    });
}

/// The bit of both words that marks an indirect write (object and closure
/// addresses are aligned, so it is free).
pub(crate) const ADDS_ONLY: usize = 1;

/// `holder` (0: nothing protected) written in `mode` (0 or [`ADDS_ONLY`]).
#[inline]
pub(crate) fn holder_in_mode(holder: usize, mode: usize) -> usize {
    if holder == 0 { 0 } else { holder | mode }
}

/// Did the interpreter call the function object `closure`? `Some(0)` for a
/// direct call, `Some(ADDS_ONLY)` for an indirect one. Clears the word either
/// way: what this function calls is not that call.
#[inline]
pub(crate) fn take_interp_callee(closure: *const crate::closure::ClosureHeader) -> Option<usize> {
    let word = INTERP_CALLEE.with(|c| c.replace(0));
    let addr = (word & crate::value::POINTER_MASK) as usize;
    (word != 0 && addr & !ADDS_ONLY == closure as usize).then_some(addr & ADDS_ONLY)
}

/// The interpreter calls `callee` (`mode`: 0, or [`ADDS_ONLY`] when another
/// function calls it for the interpreter): set the callee word for the call and
/// put the previous one back after it. A throw skips the restore; the
/// interpreter's catch clears both words ([`interp_words_clear`]).
#[cfg(feature = "dyn-eval")]
#[inline]
pub(crate) fn with_interp_callee<R>(callee: f64, mode: usize, f: impl FnOnce() -> R) -> R {
    let bits = callee.to_bits();
    let word = if bits & !crate::value::POINTER_MASK == crate::value::POINTER_TAG {
        bits | mode as u64
    } else {
        0
    };
    let prev = INTERP_CALLEE.with(|c| c.replace(word));
    let r = f();
    INTERP_CALLEE.with(|c| c.set(prev));
    r
}

/// Run the interpreted write `f` of holder `holder` (an object address, with
/// [`ADDS_ONLY`] for an indirect write; 0 writes nothing protected and leaves
/// the word alone).
#[inline]
pub(crate) fn interp_write_scope<R>(holder: usize, f: impl FnOnce() -> R) -> R {
    if holder == 0 {
        return f();
    }
    let prev = INTERP_WRITE_TARGET.with(|c| c.replace(holder));
    let r = f();
    INTERP_WRITE_TARGET.with(|c| c.set(prev));
    r
}

/// Is `holder` the object an interpreted write is writing now?
#[inline]
pub(crate) fn interp_writes(holder: usize) -> bool {
    holder != 0 && INTERP_WRITE_TARGET.with(|c| c.get()) & !ADDS_ONLY == holder
}

/// Is the interpreted write in progress an indirect one ([`ADDS_ONLY`])?
#[inline]
pub(crate) fn interp_write_is_indirect() -> bool {
    INTERP_WRITE_TARGET.with(|c| c.get()) & ADDS_ONLY != 0
}

/// The accessor `closure` (a getter or setter body) is about to run inside
/// a write. A program accessor is its own code, compiled or interpreted, not
/// the interpreted write: the word is taken off for it. A built-in accessor
/// (the `__proto__` setter, a realm global's setter) acts for the write and
/// keeps it. Returns the word to give back with [`resume_write_target`].
#[inline(always)]
pub(crate) fn suspend_write_target(closure: *const crate::closure::ClosureHeader) -> usize {
    INTERP_WRITE_TARGET.with(|c| {
        let w = c.get();
        if w == 0
            || crate::closure::closure_info(closure)
                .is_some_and(|info| info.flags & crate::closure::FN_BUILTIN != 0)
        {
            return 0;
        }
        c.set(0);
        w
    })
}

/// Give back what [`suspend_write_target`] took.
#[inline(always)]
pub(crate) fn resume_write_target(word: usize) {
    if word != 0 {
        INTERP_WRITE_TARGET.with(|c| c.set(word));
    }
}

/// Both words, for an entry into interpreted code to save.
#[cfg(feature = "dyn-eval")]
pub(crate) fn interp_words_take() -> (u64, usize) {
    (
        INTERP_CALLEE.with(|c| c.replace(0)),
        INTERP_WRITE_TARGET.with(|c| c.replace(0)),
    )
}

/// Give back what [`interp_words_take`] saved.
#[cfg(feature = "dyn-eval")]
pub(crate) fn interp_words_restore(words: (u64, usize)) {
    INTERP_CALLEE.with(|c| c.set(words.0));
    INTERP_WRITE_TARGET.with(|c| c.set(words.1));
}

/// The interpreter caught a throw: no write or call of its own is in
/// progress.
#[cfg(feature = "dyn-eval")]
pub(crate) fn interp_words_clear() {
    INTERP_CALLEE.with(|c| c.set(0));
    INTERP_WRITE_TARGET.with(|c| c.set(0));
}
