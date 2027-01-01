//! The snapshot-at-the-beginning log (GCCONC slice 3).
//!
//! While an old cycle marks, a store that overwrites a heap reference logs the
//! reference it drops, BEFORE the store. Everything reachable when marking
//! began is then either still reachable through slots the mark has not
//! visited yet, or was logged when its last such path was cut.
//!
//! - [`PERRY_GC_SATB_MARKING`] is the one byte compiled code tests (a plain
//!   load and a branch). It is set while any thread runs a full cycle's mark,
//!   and cleared when the last one ends.
//! - The log is one per-thread chunk of [`SATB_CHUNK`] raw words. A full
//!   chunk is drained on the spot into the mark seeds: the mark still runs on
//!   the mutator, so the thread that logs is the thread that marks. A mark
//!   step drains it first ([`satb_drain`]); the disarm drops it.
//! - The log holds value words as stored (NaN-boxed or bare); the drain
//!   decodes them with the store barrier's own shade, so a word form the
//!   barrier shades and the log drops cannot drift apart.
//!
//! No other table: the chunk is the SATB buffer the design names.
use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicU8, AtomicU32, Ordering};

crate::cteval!(pure);
/// Non-zero while some thread's full cycle is marking. Read by compiled code
/// before a store that may drop a reference (`write_barrier.rs`).
#[unsafe(no_mangle)]
pub static PERRY_GC_SATB_MARKING: AtomicU8 = AtomicU8::new(0);

/// Threads whose full cycle is marking; the byte above mirrors `!= 0`.
static SATB_MARKING_THREADS: AtomicU32 = AtomicU32::new(0);

/// Entries per chunk (8 KiB).
pub(in crate::gc) const SATB_CHUNK: usize = 1024;

crate::perry_thread_local! {
    static SATB_LOG: UnsafeCell<Vec<u64>> = const { UnsafeCell::new(Vec::new()) };
    static SATB_ARMED_HERE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Is some cycle marking? One relaxed byte load.
#[inline(always)]
pub(crate) fn satb_marking() -> bool {
    PERRY_GC_SATB_MARKING.load(Ordering::Relaxed) != 0
}

/// Open this thread's log for a full cycle's mark (idempotent per thread).
pub(in crate::gc) fn satb_arm() {
    if SATB_ARMED_HERE.with(|armed| armed.replace(true)) {
        return;
    }
    // Reserve the chunk now so a logging store never allocates.
    SATB_LOG.with(|log| unsafe { (*log.get()).reserve(SATB_CHUNK) });
    if SATB_MARKING_THREADS.fetch_add(1, Ordering::SeqCst) == 0 {
        PERRY_GC_SATB_MARKING.store(1, Ordering::SeqCst);
    }
    crate::string::hide_weak_names(true);
}

/// Close this thread's log: the cycle's marks are final, so what is still
/// logged is dropped.
pub(in crate::gc) fn satb_disarm() {
    if !SATB_ARMED_HERE.with(|armed| armed.replace(false)) {
        return;
    }
    let _ = SATB_LOG.try_with(|log| unsafe { (*log.get()).clear() });
    if SATB_MARKING_THREADS.fetch_sub(1, Ordering::SeqCst) == 1 {
        PERRY_GC_SATB_MARKING.store(0, Ordering::SeqCst);
    }
    crate::string::hide_weak_names(false);
}

/// The pre-store half of the barrier: log the word `slot` holds before the
/// caller overwrites it. One byte load when no cycle marks.
///
/// # Safety
/// `slot` is a readable, aligned heap slot the caller is about to store into.
#[inline(always)]
pub(crate) unsafe fn satb_pre_store(slot: *const u64) {
    if satb_marking() {
        satb_log_slot(slot);
    }
}

/// [`satb_pre_store`] for a slot that holds a machine pointer (`*mut T`,
/// `usize`) rather than an eight-byte value word: log the pointer, not the
/// eight bytes at the slot.
///
/// On ILP32 targets (wasm32) such a field is four bytes and the four bytes
/// after it are another field or header padding that nothing writes (an
/// array's `named` is followed by `_ek_pad`). Read as a `u64` the word carries
/// whatever the nursery held there, which the drain's decode rejects as out of
/// range; the edge is then never shaded and a reference the snapshot held is
/// swept while its owner is still live. Native 64-bit reads the same eight
/// bytes either way.
///
/// # Safety
/// `slot` is a readable, aligned heap slot the caller is about to store into.
#[inline(always)]
pub(crate) unsafe fn satb_pre_store_ptr<T>(slot: *const T) {
    const { assert!(std::mem::size_of::<T>() == std::mem::size_of::<usize>()) };
    if satb_marking() {
        satb_log_ptr_slot(slot as *const usize);
    }
}

#[cold]
#[inline(never)]
unsafe fn satb_log_ptr_slot(slot: *const usize) {
    satb_log_value(slot.read() as u64);
}

/// [`satb_pre_store`] for `n` contiguous slots a dropper is about to
/// overwrite, truncate, move over or free: one flag load per call.
///
/// # Safety
/// `slots..slots + n` are readable, aligned heap slots.
#[inline]
pub(crate) unsafe fn satb_log_range(slots: *const u64, n: usize) {
    if !satb_marking() {
        return;
    }
    for i in 0..n {
        satb_log_value(slots.add(i).read());
    }
}

/// [`satb_log_range`] for the store a growing Map or Set retires, which is empty after it:
/// `used` entries of `words` slots.
///
/// # Safety
/// As [`satb_log_range`].
pub(crate) unsafe fn satb_retire_run(slots: *const u64, used: &mut usize, words: usize) {
    let used = std::mem::take(used);
    if !crate::pheap::cmark::sabotaged2(crate::pheap::cmark::S2_GROWSILENT) {
        satb_log_range(slots, used * words);
    }
}

/// `n` slots a container keeps as room after their values left it (moved down or
/// dropped; [`satb_log_range`] has logged them). No trace reads that room (R-SLOTS), but the
/// check of the t0 copy and a dump of the heap are clearer without names of dead cells.
///
/// # Safety
/// `slots..slots + n` are writable, aligned heap slots of one cell.
#[inline]
pub(crate) unsafe fn clear_vacated_slots(slots: *mut u64, n: usize) {
    for i in 0..n {
        // GC_STORE_AUDIT(NON_POINTER): `undefined` names no cell.
        slots.add(i).write(crate::value::TAG_UNDEFINED);
    }
}

#[cold]
#[inline(never)]
unsafe fn satb_log_slot(slot: *const u64) {
    satb_log_value(slot.read());
}

/// Log one dropped word. Words that carry no heap reference (numbers, inline
/// tags) are not logged. A native id (`HANDLE_TAG`) is logged: it owns traced
/// provider edges, and the drain offers it to its provider (one path: no
/// store-time offer).
#[inline]
pub(crate) fn satb_log_value(bits: u64) {
    if bits == 0
        || (super::super::barrier_store::barrier_scalar_child_skips(bits)
            && bits & crate::value::TAG_MASK != crate::value::HANDLE_TAG)
    {
        return;
    }
    // The marking byte is set for a mark on any thread, but each thread marks
    // only its own heap. A word logged here with no mark on this thread would
    // stay until the next one, after a young collection may have freed what it
    // names.
    if !SATB_ARMED_HERE.with(std::cell::Cell::get) {
        return;
    }
    #[cfg(test)]
    if SATB_LOG_SABOTAGED.with(std::cell::Cell::get) {
        return;
    }
    let full = SATB_LOG.with(|log| unsafe {
        let log = &mut *log.get();
        log.push(bits);
        log.len() >= SATB_CHUNK
    });
    if full && crate::pheap::cmark::marking() {
        SATB_LOG.with(|log| unsafe { crate::pheap::cmark::hand_over(&mut *log.get(), true) });
    } else if full {
        satb_drain();
    }
}

/// [`satb_log_value`] for a handle id that native code gives the program. The caller may hold
/// a lock of the id's registry, so nothing is offered to the provider here: a full chunk goes
/// to the marker of the page heap, which keeps the id.
pub(crate) fn satb_log_id(bits: u64) {
    use crate::pheap::cmark;
    // Armed: this thread has a heap, and its own cycle marks. An exact trace arms the log
    // too, but the program does not run beside it: only a provider boxes an id then, its
    // own, in the drain that offers it, and the drain would never come to an end.
    if !SATB_ARMED_HERE.with(std::cell::Cell::get)
        || !cmark::marking()
        || cmark::sabotaged(cmark::SAB_NOWEAKLOG)
    {
        return;
    }
    SATB_LOG.with(|log| unsafe {
        let log = &mut *log.get();
        log.push(bits);
        if log.len() >= SATB_CHUNK {
            cmark::hand_over(log, true);
        }
    });
}

/// Shade every logged word of this thread and empty the log. Returns the
/// number of words drained. The shade is the store barrier's
/// (`incremental_mark_barrier_value`): marked words are skipped, white ones
/// are marked and pushed as mark seeds. The log is empty unless this thread's
/// own full cycle marks.
pub(in crate::gc) fn satb_drain() -> usize {
    // cmark: while this heap's full marker runs, the log is its input and
    // the chunk is handed over whole (`cmark::hand_over`).
    if crate::pheap::cmark::marking() {
        return SATB_LOG
            .with(|log| unsafe { crate::pheap::cmark::hand_over(&mut *log.get(), false) });
    }
    SATB_LOG.with(|log| {
        let mut n = 0;
        loop {
            // Take one word at a time: the shade never logs, but keep the
            // borrow short in case a later shade does.
            let next = unsafe { (*log.get()).pop() };
            let Some(bits) = next else { break };
            super::incremental_mark_barrier_value(bits);
            n += 1;
        }
        n
    })
}

/// This thread's logged words (tests).
#[cfg(test)]
pub(in crate::gc) fn satb_logged_for_tests() -> Vec<u64> {
    SATB_LOG.with(|log| unsafe { (*log.get()).clone() })
}

#[cfg(test)]
thread_local! {
    /// Sabotage switch for the lost-object fixture: the log drops every word.
    pub(in crate::gc) static SATB_LOG_SABOTAGED: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
}
