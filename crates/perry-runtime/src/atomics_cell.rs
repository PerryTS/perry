//! Sequentially consistent hardware atomics on one element of a byte-cell view.
//!
//! The element address is derived from the runtime's own storage layout
//! (`buffer::bytes::span`: the view's window into its owner, inline or out of
//! line, or the process-global SharedArrayBuffer store) and the atomic
//! instruction runs in the same allocation-free `no_gc` scope, so the owner
//! cannot move or be freed between the address computation and the access.
//!
//! Alignment: every owner store starts 8-aligned (arena cells, `Backing`, and
//! the SharedArrayBuffer block all allocate at 8), a typed-array view's byte
//! offset is a multiple of its element size (checked at construction), and a
//! `Buffer` is one byte wide. The address is still checked before use, because
//! an unaligned `from_ptr` is undefined behaviour and a host-supplied backing
//! carries no such promise.

use std::sync::atomic::{AtomicU16, AtomicU32, AtomicU64, AtomicU8, Ordering::SeqCst};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Op {
    Load,
    Store,
    Add,
    Sub,
    And,
    Or,
    Xor,
    Exchange,
    /// Compares against the first operand, installs the second.
    CompareExchange,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Fail {
    /// Detached, out of bounds, or not a byte cell: a `TypeError`.
    Detached,
    /// The element lies past the view's current end: a `RangeError`.
    Range,
    Misaligned,
    /// `index` is not a valid integer index into the view's current extent.
    BadIndex,
}

macro_rules! sized {
    ($atomic:ty, $int:ty, $ptr:expr, $op:expr, $a:expr, $b:expr) => {{
        let cell = <$atomic>::from_ptr($ptr as *mut $int);
        let a = $a as $int;
        (match $op {
            Op::Load => cell.load(SeqCst),
            Op::Store => {
                cell.store(a, SeqCst);
                a
            }
            Op::Add => cell.fetch_add(a, SeqCst),
            Op::Sub => cell.fetch_sub(a, SeqCst),
            Op::And => cell.fetch_and(a, SeqCst),
            Op::Or => cell.fetch_or(a, SeqCst),
            Op::Xor => cell.fetch_xor(a, SeqCst),
            Op::Exchange => cell.swap(a, SeqCst),
            Op::CompareExchange => match cell.compare_exchange(a, $b as $int, SeqCst, SeqCst) {
                Ok(previous) | Err(previous) => previous,
            },
        }) as u64
    }};
}

/// One atomic operation on `size` bytes at `ptr`. Returns the previous value
/// zero-extended (for `Store`, the stored bits). Operands are truncated to the
/// element width, which is the spec's modular conversion to the element type.
///
/// # Safety
/// `ptr` is valid for `size` bytes and aligned to `size`; `size` is 1, 2, 4 or 8.
pub(crate) unsafe fn apply_raw(ptr: *mut u8, size: usize, op: Op, a: u64, b: u64) -> u64 {
    match size {
        1 => sized!(AtomicU8, u8, ptr, op, a, b),
        2 => sized!(AtomicU16, u16, ptr, op, a, b),
        4 => sized!(AtomicU32, u32, ptr, op, a, b),
        _ => sized!(AtomicU64, u64, ptr, op, a, b),
    }
}

/// Resolve element `index` of the byte cell `view` (a NaN-boxed pointer) and
/// apply `op` to it with nothing in between that can run user code, allocate,
/// or collect.
pub(crate) fn apply(
    view: f64,
    index: usize,
    size: usize,
    op: Op,
    a: u64,
    b: u64,
) -> Result<u64, Fail> {
    apply_at(view, Ok(index), size, op, a, b)
}

/// [`apply`] for a Number `index` that has not been range-checked: the
/// extent check and the instruction share one resolution of the view, so a
/// detached view is reported before a bad index, as ValidateAtomicAccess does.
pub(crate) fn apply_number_index(
    view: f64,
    index: f64,
    size: usize,
    op: Op,
    a: u64,
    b: u64,
) -> Result<u64, Fail> {
    let integer = if index.is_nan() { 0.0 } else { index.trunc() };
    let valid = (0.0..=9_007_199_254_740_991.0).contains(&integer);
    apply_at(
        view,
        valid.then_some(integer as usize).ok_or(()),
        size,
        op,
        a,
        b,
    )
}

fn apply_at(
    view: f64,
    index: Result<usize, ()>,
    size: usize,
    op: Op,
    a: u64,
    b: u64,
) -> Result<u64, Fail> {
    crate::buffer::bytes::no_gc(|_| {
        let span = crate::buffer::bytes::span(view, op != Op::Load).map_err(|_| Fail::Detached)?;
        let index = index.map_err(|()| Fail::BadIndex)?;
        let end = index
            .checked_add(1)
            .and_then(|n| n.checked_mul(size))
            .ok_or(Fail::Range)?;
        if end > span.len {
            return Err(Fail::Range);
        }
        let ptr = span.ptr.wrapping_add(index * size);
        if !(ptr as usize).is_multiple_of(size) {
            return Err(Fail::Misaligned);
        }
        // SAFETY: `ptr..ptr + size` lies inside the span, which stays valid
        // for this scope (no allocation, no JS), and was checked aligned.
        Ok(unsafe { apply_raw(ptr, size, op, a, b) })
    })
}

/// The byte address of element `index`, or `None` if it does not resolve. Only
/// a process-lifetime SharedArrayBuffer store keeps this address valid after
/// the call (the futex table key).
pub(crate) fn element_addr(view: f64, index: usize, size: usize) -> Option<usize> {
    crate::buffer::bytes::no_gc(|_| {
        let span = crate::buffer::bytes::span(view, false).ok()?;
        (index.checked_add(1)?.checked_mul(size)? <= span.len)
            .then(|| span.ptr as usize + index * size)
    })
}
