//! The `JSON.stringify` calls in flight on this thread.
//!
//! One entry per call, holding the `STRINGIFY_STACK` length at its entry and
//! the frame mark of the entry point (`crate::exception::marks`). A JS throw
//! out of a replacer, getter or `toJSON` skips the call's exit code (the
//! transport runs no Rust destructors), so the catching landing pad pops the
//! abandoned calls and truncates `STRINGIFY_STACK` to what the oldest of them
//! found. A counter restored by the exit code left the throwing call counted
//! and its open objects on the stack, and the next call on one of them threw
//! a false "circular structure" `TypeError` (#17144).
//!
//! A field of the per-thread record of frame-marked stacks
//! ([`crate::exception::marks::CatchStacks`]).
use super::STRINGIFY_STACK;

static STRINGIFY_CALLS: crate::exception::marks::CatchStackKey<usize> =
    crate::exception::marks::CatchStackKey::new(|stacks| &stacks.stringify);

/// Enter a call owned by the calling frame; returns how many calls were
/// already in flight. `#[inline(always)]`: the frame mark must be read in
/// the owner.
#[inline(always)]
pub(crate) fn stringify_enter() -> usize {
    // A verdict without a walk (a callable proxy is left out) must not reach
    // this call.
    super::TO_JSON_RESOLVED_FOR.with(|c| c.set(0));
    let mark = crate::exception::frame_mark();
    let open = STRINGIFY_STACK.with(|s| s.borrow().len());
    STRINGIFY_CALLS.with(|calls| {
        let mut calls = calls.borrow_mut();
        let prior = calls.len();
        calls.push(mark, open);
        prior
    })
}

pub(crate) fn stringify_exit() {
    STRINGIFY_CALLS.with(|calls| {
        calls.borrow_mut().pop();
    });
}

fn truncate_calls(depth: usize) {
    let open = STRINGIFY_CALLS.with(|calls| {
        let mut calls = calls.borrow_mut();
        let open = calls.get(depth).copied();
        calls.truncate(depth);
        open
    });
    if let Some(open) = open {
        STRINGIFY_STACK.with(|s| s.borrow_mut().truncate(open));
    }
}

/// Landing pad at stack pointer `sp`: drop the calls the throw abandoned.
pub(crate) fn stringify_calls_unwind_to(sp: usize) {
    truncate_calls(STRINGIFY_CALLS.with(|calls| calls.borrow().unwound_len(sp)));
}

#[cfg(any(test, target_os = "wasi"))]
pub(crate) fn stringify_calls_restore_depth(depth: usize) {
    truncate_calls(depth);
}

pub(crate) fn stringify_calls_check_marks(sp: usize) {
    STRINGIFY_CALLS.with(|calls| {
        crate::exception::marks::check_marks(calls.borrow().marks(), sp, "stringify")
    });
}

#[cfg(test)]
pub(crate) fn stringify_calls_depth() -> usize {
    STRINGIFY_CALLS.with(|calls| calls.borrow().len())
}

#[cfg(test)]
pub(crate) fn test_push_catch_stringify(mark: usize) {
    let open = STRINGIFY_STACK.with(|s| s.borrow().len());
    STRINGIFY_CALLS.with(|calls| calls.borrow_mut().push(mark, open));
}
