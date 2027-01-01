//! Memory goes back to the system beside the program.
//!
//! The kernel needs 70 to 100 ms to take back 1 GiB, and the program stood still
//! for it. So a collection only hands over what is free: regions of the page heap
//! ([`hand_over`]) and the wish to purge the allocator ([`owe_purge`]). The
//! helper thread ([`super::helper`]) does the system calls, a region at a time.
//!
//! - One region's worth is given back on the spot ([`settle`]); more starts the
//!   helper. Without one, every collection and every step of a park gives back
//!   one region's worth ([`portion`]).
//! - Nobody waits for the helper. A heap that grows while memory is owed first
//!   gives back as much as it is about to take ([`before_growth`]), so what is
//!   resident never exceeds what it was when the memory was handed over.
//! - Handed-over regions are released in order, one at a time ([`TURN`]): a
//!   region's own entry comes before the one that unmaps it.
//! - A region handed over holds no cell. A marking cycle reads cells that lived
//!   when it began, so none of its reads goes there; it is the page heap that
//!   took the region out of its lists, or withholds its pages, before this module
//!   hears of it.
//! - The end of the process does not wait: the thread is never joined.

use super::helper;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering::*};
use std::sync::{Mutex, MutexGuard};

/// `n` regions at `base` to unmap; `n == 0`: the free pages of one that stays.
type Entry = (usize, usize);
static REGIONS: Mutex<VecDeque<Entry>> = Mutex::new(VecDeque::new());
/// Entries in [`REGIONS`], read without the lock.
static ENTRIES: AtomicUsize = AtomicUsize::new(0);
/// Someone releases an entry.
static TURN: AtomicBool = AtomicBool::new(false);

/// The allocator's purge: owed for what its own delay has passed on, or for all.
static PURGE: AtomicU8 = AtomicU8::new(0);
const EXPIRED: u8 = 1;
const ALL: u8 = 2;

fn regions() -> MutexGuard<'static, VecDeque<Entry>> {
    REGIONS.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) fn hand_over(base: usize, n: usize) {
    regions().push_back((base, n));
    ENTRIES.fetch_add(1, Release);
    helper::wake();
}

/// The free memory of the allocator is owed; `force`: also what was freed so
/// recently that the allocator would wait.
pub(super) fn owe_purge(force: bool) {
    PURGE.fetch_max(if force { ALL } else { EXPIRED }, AcqRel);
    helper::wake();
}

fn owed() -> bool {
    ENTRIES.load(Acquire) != 0 || PURGE.load(Acquire) != 0
}

/// Is memory owed that no helper will give back?
pub(super) fn owed_here() -> bool {
    owed() && !helper::running()
}

/// Release the oldest entry. False: there is none, or (without `wait`) another
/// thread is at it.
fn release_next(wait: bool) -> bool {
    if ENTRIES.load(Acquire) == 0 {
        return false;
    }
    while TURN
        .compare_exchange(false, true, Acquire, Relaxed)
        .is_err()
    {
        if !wait {
            return false;
        }
        std::thread::yield_now();
    }
    let entry = regions().pop_front();
    if let Some((base, n)) = entry {
        ENTRIES.fetch_sub(1, Release);
        if n == 0 {
            crate::pheap::give_pages(base);
        } else {
            crate::arena::release_retired(base, n);
        }
    }
    TURN.store(false, Release);
    entry.is_some()
}

/// One region's worth of the allocator's free memory. False: none is owed.
fn purge_next() -> bool {
    let level = PURGE.swap(0, AcqRel);
    if level != 0 && purge(level == ALL) {
        PURGE.fetch_max(level, AcqRel);
    }
    level != 0
}

#[cfg(all(target_pointer_width = "64", feature = "alloc-mimalloc"))]
fn purge(force: bool) -> bool {
    const SLICE: usize = 64 * 1024;
    unsafe { libmimalloc_sys::mi_arenas_purge(force, crate::pheap::REGION_BYTES / SLICE) }
}
#[cfg(not(all(target_pointer_width = "64", feature = "alloc-mimalloc")))]
fn purge(_force: bool) -> bool {
    false
}

/// A piece of the helper's work.
pub(super) fn work() -> bool {
    release_next(true) || purge_next()
}

/// Give back one entry, or one region's worth of the allocator's memory.
pub(super) fn portion() {
    if !release_next(false) {
        purge_next();
    }
}

/// The end of a collection, and a park: what is left after one portion is the
/// helper's.
pub(super) fn settle() {
    if owed_here() {
        portion();
        if owed() {
            helper::start();
        }
    }
}

/// The page heap or an arena is about to map `n` regions.
#[inline]
pub(crate) fn before_growth(n: usize) {
    if owed() {
        pay_growth(n);
    }
}
#[cold]
fn pay_growth(n: usize) {
    let mut paid = 0;
    while paid < n && owed() {
        portion();
        paid += 1;
    }
}

/// Every region owed goes back before this returns: the address space is used
/// up. True if there was one.
pub(crate) fn regions_now() -> bool {
    let mut any = false;
    while release_next(true) {
        any = true;
    }
    any
}

/// Everything goes back before this returns: an allocation has failed.
pub(super) fn all_now() {
    while work() {}
}

/// `fork` copies the lock as it is, so nobody may hold it.
#[cfg(unix)]
struct Held(std::cell::UnsafeCell<Option<MutexGuard<'static, VecDeque<Entry>>>>);
#[cfg(unix)]
unsafe impl Sync for Held {}
#[cfg(unix)]
static HELD: Held = Held(std::cell::UnsafeCell::new(None));

#[cfg(unix)]
pub(super) fn before_fork() {
    let guard = regions();
    unsafe { *HELD.0.get() = Some(guard) };
}

/// The child has no helper: what the parent's was releasing at that moment stays
/// out of use in the child (one region), the rest is owed as before.
#[cfg(unix)]
pub(super) fn after_fork(child: bool) {
    if child {
        TURN.store(false, Release);
        #[cfg(all(target_pointer_width = "64", feature = "alloc-mimalloc"))]
        unsafe {
            libmimalloc_sys::mi_arenas_purge_after_fork()
        };
    }
    unsafe { *HELD.0.get() = None };
}

#[cfg(test)]
#[path = "give_back_tests.rs"]
mod tests;
