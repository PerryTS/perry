//! The `JSON.stringify` calls in flight on this thread.
//!
//! A getter, a `toJSON`, a replacer or a proxy trap can call `JSON.stringify`
//! while another call runs. The walks keep a call's state in thread-locals: the
//! open objects, the pending `toJSON` key, the verdicts of the `toJSON` lookup
//! and the shape templates. Each call starts with its own and hands back what it
//! found, held here, one entry per call.
//!
//! An entry also has the frame mark of the entry point
//! (`crate::exception::marks`). A JS throw out of user code skips the call's exit
//! code (the transport runs no Rust destructors), so the catching landing pad
//! closes the abandoned calls, and hands back what the oldest of them found.
//!
//! A field of the per-thread record of frame-marked stacks
//! ([`crate::exception::marks::CatchStacks`]).
use super::{
    SHAPE_CACHE, STRINGIFY_STACK, SUPPRESS_NEXT_TO_JSON, TO_JSON_KEY, TO_JSON_RESOLVED_FOR,
    clear_shape_cache,
};

/// What a call found at its entry.
pub(crate) struct CallerState {
    /// The length of `STRINGIFY_STACK`: the call's own open objects start here.
    open: usize,
    /// `TO_JSON_KEY` of the call that runs the user code.
    key: String,
    /// `SUPPRESS_NEXT_TO_JSON` of that call.
    suppress: bool,
}

static STRINGIFY_CALLS: crate::exception::marks::CatchStackKey<CallerState> =
    crate::exception::marks::CatchStackKey::new(|stacks| &stacks.stringify);

/// Enter a call owned by the calling frame. `#[inline(always)]`: the frame mark
/// must be read in the owner.
#[inline(always)]
pub(crate) fn stringify_enter() {
    open_call(crate::exception::frame_mark());
}

fn open_call(mark: usize) {
    let nested = STRINGIFY_CALLS.with(|calls| !calls.borrow().is_empty());
    // Outside a call an armed guard is what a throw left.
    let suppress = SUPPRESS_NEXT_TO_JSON.with(|c| c.replace(false)) && nested;
    TO_JSON_RESOLVED_FOR.with(|c| c.set(0));
    let key = if nested {
        // The caller's templates stay in their frame, a root of the collector.
        SHAPE_CACHE.with(|c| c.borrow_mut().push(Vec::new()));
        TO_JSON_KEY.with(|key| std::mem::take(&mut *key.borrow_mut()))
    } else {
        String::new()
    };
    let open = STRINGIFY_STACK.with(|s| {
        let mut s = s.borrow_mut();
        s.base = s.len();
        s.base
    });
    let caller = CallerState {
        open,
        key,
        suppress,
    };
    STRINGIFY_CALLS.with(|calls| calls.borrow_mut().push(mark, caller));
}

pub(crate) fn stringify_exit() {
    close_calls(STRINGIFY_CALLS.with(|calls| calls.borrow().len()) - 1);
}

/// Close the calls above `depth` and hand back what the oldest of them found.
fn close_calls(depth: usize) {
    let (oldest, base) = STRINGIFY_CALLS.with(|calls| {
        let mut calls = calls.borrow_mut();
        let mut oldest = None;
        while calls.len() > depth {
            oldest = calls.pop();
        }
        (oldest, calls.last().map_or(0, |call| call.open))
    });
    let Some(oldest) = oldest else {
        return;
    };
    STRINGIFY_STACK.with(|s| {
        let mut s = s.borrow_mut();
        s.truncate(oldest.open);
        s.base = base;
    });
    SUPPRESS_NEXT_TO_JSON.with(|c| c.set(oldest.suppress));
    // An address found at the entry may name another object by now.
    TO_JSON_RESOLVED_FOR.with(|c| c.set(0));
    if depth == 0 {
        clear_shape_cache();
    } else {
        // Frame `n` belongs to the call with `n` calls below it.
        SHAPE_CACHE.with(|c| c.borrow_mut().truncate(depth));
        TO_JSON_KEY.with(|key| *key.borrow_mut() = oldest.key);
    }
}

/// Landing pad at stack pointer `sp`: close the calls the throw abandoned.
pub(crate) fn stringify_calls_unwind_to(sp: usize) {
    close_calls(STRINGIFY_CALLS.with(|calls| calls.borrow().unwound_len(sp)));
}

#[cfg(any(test, target_os = "wasi"))]
pub(crate) fn stringify_calls_restore_depth(depth: usize) {
    close_calls(depth);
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
    open_call(mark);
}

#[cfg(test)]
#[path = "stringify_calls_tests.rs"]
mod tests;
