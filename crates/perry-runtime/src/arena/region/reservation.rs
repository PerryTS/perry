//! One reservation; descriptors remain readable after payload retirement.
//! Classification copies facts, never pins payload or remote bitmap storage.
//!
//! The page heap's regions come from here on every target. The block heap's
//! extents come from here on Linux only (elsewhere `super::apple`,
//! `super::windows` or the allocator back them), so off Linux its entry
//! points below have no caller.
#![cfg_attr(not(target_os = "linux"), allow(dead_code))]
use super::{Kind, META};
use crate::pheap::os;
/// One slot of the reservation: a region of the page heap (and, on Linux, the
/// block heap's extent unit `super::ALIGN`).
pub(crate) const SLOT: usize = 1 << SLOT_SHIFT;
const SLOT_SHIFT: u32 = 21;
const ALIGN: usize = SLOT;
const _: () = assert!(SLOT == crate::pheap::REGION_BYTES);
use crate::arena::{HeapGeneration, HeapSpace, RegionOwnership};
use std::sync::atomic::{AtomicPtr, AtomicU64, AtomicUsize, Ordering::SeqCst};
use std::sync::{Mutex, OnceLock};
/// 1 TiB, or every whole slot of a 32-bit address space but the last (`base +
/// len` fits a `usize`).
const MAX_PAYLOAD: usize = match 1usize.checked_shl(40) {
    Some(len) => len,
    None => usize::MAX & !(ALIGN - 1),
};
const MIN_PAYLOAD: usize = 16 * ALIGN;
const MAPPED: u64 = 1;
const UPDATING: u64 = 2;
/// Retired, but its memory is still owed to the system (`gc::give_back`): no
/// mapping may take the slot yet.
const LEAVING: u64 = 4;
#[repr(C, align(128))]
struct Descriptor {
    publication: AtomicU64,
    incarnation: AtomicU64,
    base: AtomicUsize,
    end: AtomicUsize,
    owner: AtomicU64,
    thread: AtomicUsize,
    starts: AtomicUsize,
    payload_cells: AtomicUsize,
    /// The remembered bitmap of an old block (`arena::remembered_slots`):
    /// mapped when the published space is Old or PromotedYoung and the block
    /// has metadata, else 0. With `remembered_words` (W) it puts the
    /// slot bits at a fixed offset from the descriptor, so the barrier reaches
    /// a bit by address arithmetic. Written with `starts` and the space, in the
    /// 64 bytes this 128-aligned descriptor had unused.
    remembered: AtomicUsize,
    remembered_words: AtomicUsize,
}
struct Reservation {
    descriptors: usize,
    base: usize,
    len: usize,
    allocation: Mutex<()>,
}
static INITIAL: OnceLock<Option<Box<Reservation>>> = OnceLock::new();
static RESERVATION: AtomicPtr<Reservation> = AtomicPtr::new(std::ptr::null_mut());
static SERIAL: AtomicU64 = AtomicU64::new(1);
fn serial() -> u64 {
    let n = SERIAL.fetch_add(1, SeqCst);
    assert!(n < (1 << 48), "region incarnation exhausted");
    n << 16
}
fn space_bits(space: HeapSpace) -> u64 {
    (match space {
        HeapSpace::Unknown => 0,
        HeapSpace::NurseryEden => 1,
        HeapSpace::Survivor0 => 2,
        HeapSpace::Survivor1 => 3,
        HeapSpace::Longlived => 4,
        HeapSpace::Old => 5,
        HeapSpace::PromotedYoung => 6,
        HeapSpace::Paged => 7,
    }) << 4
}
fn decode_space(word: u64) -> HeapSpace {
    match (word >> 4) & 15 {
        1 => HeapSpace::NurseryEden,
        2 => HeapSpace::Survivor0,
        3 => HeapSpace::Survivor1,
        4 => HeapSpace::Longlived,
        5 => HeapSpace::Old,
        6 => HeapSpace::PromotedYoung,
        7 => HeapSpace::Paged,
        _ => HeapSpace::Unknown,
    }
}
fn kind_bits(kind: Kind) -> u64 {
    (match kind {
        Kind::NurseryBlock => 1,
        Kind::OldBlock => 2,
        Kind::LargeObject => 3,
        #[cfg(target_os = "linux")]
        Kind::ByteStore => 4,
        #[cfg(target_os = "linux")]
        Kind::Payload => 5,
    }) << 8
}
/// A quarter of a limited address space (an unlimited one answers a value
/// whose quarter is above `MAX_PAYLOAD`).
fn initial_payload_len(limit: Option<u64>) -> usize {
    #[cfg(test)]
    if sabotaged("sizing") {
        return MAX_PAYLOAD;
    }
    let len = match limit {
        Some(limit) => MAX_PAYLOAD.min(usize::try_from(limit / 4).unwrap_or(usize::MAX)),
        None => MAX_PAYLOAD,
    };
    len & !(ALIGN - 1)
}

#[cfg(test)]
static SNAPSHOT_READS: AtomicUsize = AtomicUsize::new(0);

impl Reservation {
    /// wasm: the reservation is the index range of the linear memory. A slot
    /// belongs to it from the first [`Self::grow`] that returned it
    /// ([`Self::holds`]); every other slot is another user's memory or not
    /// there yet.
    #[cfg(target_family = "wasm")]
    unsafe fn reserve() -> Option<Box<Self>> {
        let len = MAX_PAYLOAD;
        let table = len / ALIGN * std::mem::size_of::<Descriptor>();
        let descriptors = os::grow(table, os::page());
        (descriptors != 0).then(|| {
            Box::new(Self {
                descriptors,
                base: 0,
                len,
                allocation: Mutex::new(()),
            })
        })
    }

    /// `count` new slots at the end of the linear memory, zeroed.
    #[cfg(target_family = "wasm")]
    unsafe fn grow(&self, count: usize) -> Option<usize> {
        let base = os::grow(count * ALIGN, ALIGN);
        (base != 0).then_some(base >> SLOT_SHIFT)
    }

    /// The reservation holds all its address space from the start.
    #[cfg(not(target_family = "wasm"))]
    unsafe fn grow(&self, _count: usize) -> Option<usize> {
        None
    }

    /// Is the slot's address space the reservation's? On wasm a slot that was
    /// published once is (the incarnation survives retirement).
    #[inline]
    fn holds(d: &Descriptor) -> bool {
        !cfg!(target_family = "wasm") || d.incarnation.load(SeqCst) != 0
    }

    /// The first of the lowest `count` consecutive free slots.
    fn free_run(&self, count: usize) -> Option<usize> {
        let mut run = 0;
        for slot in 0..self.len / ALIGN {
            let d = self.descriptor(slot);
            if d.publication.load(SeqCst) & (MAPPED | LEAVING) != 0 || !Self::holds(d) {
                run = 0;
                continue;
            }
            run += 1;
            if run == count {
                return Some(slot + 1 - count);
            }
        }
        None
    }

    #[cfg(not(target_family = "wasm"))]
    unsafe fn reserve() -> Option<Box<Self>> {
        // Never more than the system could back (`os::backing_limit`: no
        // bound on Linux and macOS), in whole slots.
        let backing = os::backing_limit()
            .checked_next_multiple_of(ALIGN)
            .unwrap_or(usize::MAX & !(ALIGN - 1));
        let mut len = initial_payload_len(os::address_limit()).min(backing);
        while len >= MIN_PAYLOAD {
            let prefix =
                (len / ALIGN * std::mem::size_of::<Descriptor>() + ALIGN - 1) & !(ALIGN - 1);
            let total = prefix + len;
            let aligned = os::reserve(total, ALIGN);
            if aligned == 0 {
                len = (len / 2) & !(ALIGN - 1);
                continue;
            }
            if !os::commit_sparse(aligned, prefix) {
                os::unreserve(aligned, total);
                len = (len / 2) & !(ALIGN - 1);
                continue;
            }
            #[cfg(target_os = "linux")]
            super::advise_thp(aligned as *mut _, prefix, libc::MADV_NOHUGEPAGE);
            return Some(Box::new(Self {
                descriptors: aligned,
                base: aligned + prefix,
                len,
                allocation: Mutex::new(()),
            }));
        }
        None
    }
    fn descriptor(&self, slot: usize) -> &Descriptor {
        debug_assert!(slot < self.len / ALIGN);
        // Callers range-check addresses or bound their entire slot run first.
        // Demand-zero bytes are valid zero-valued atomics. Never decommit
        // this prefix: publication and incarnation must survive reuse.
        unsafe {
            &*((self.descriptors + slot * std::mem::size_of::<Descriptor>()) as *const Descriptor)
        }
    }
    /// No lookup finds the slots of the mapping at `data` any more. Under the
    /// allocation lock. `bits`: [`LEAVING`] or 0.
    unsafe fn retire(&self, data: usize, mapped: usize, bits: u64) {
        let first = self.slot(data).expect("foreign region free");
        assert!(
            mapped / ALIGN <= self.len / ALIGN - first,
            "region free outside reservation"
        );
        for index in first..first + mapped / ALIGN {
            let d = self.descriptor(index);
            assert_eq!(d.base.load(SeqCst), data);
            #[cfg(test)]
            if sabotaged("retire") {
                continue;
            }
            d.remembered.store(0, SeqCst);
            d.publication.store(serial() | bits, SeqCst);
        }
    }
    fn slot(&self, addr: usize) -> Option<usize> {
        let relative = addr.wrapping_sub(self.base);
        (relative < self.len).then_some(relative >> SLOT_SHIFT)
    }
}
fn initialized() -> Option<&'static Reservation> {
    INITIAL
        .get_or_init(|| {
            let reservation = unsafe { Reservation::reserve() };
            if let Some(ref r) = reservation {
                RESERVATION.store(&**r as *const Reservation as *mut Reservation, SeqCst);
            }
            reservation
        })
        .as_deref()
}
fn existing() -> Option<&'static Reservation> {
    let ptr = RESERVATION.load(SeqCst);
    if ptr.is_null() {
        None
    } else {
        Some(unsafe { &*ptr })
    }
}
#[inline(always)]
fn generation_for_space(space: HeapSpace) -> HeapGeneration {
    match space {
        HeapSpace::NurseryEden | HeapSpace::Survivor0 | HeapSpace::Survivor1 => {
            HeapGeneration::Nursery
        }
        HeapSpace::Longlived => HeapGeneration::Longlived,
        HeapSpace::Old | HeapSpace::PromotedYoung => HeapGeneration::Old,
        // Unresolved: the cell decides (`resolve`).
        HeapSpace::Unknown | HeapSpace::Paged => HeapGeneration::Unknown,
    }
}

/// Only the owning OS thread writes its live descriptor. After mapped presence
/// and native-thread identity are checked, it can read exactly the fields it
/// needs without a remote snapshot or version recheck. No payload is accessed.
/// All fields stay atomic because remote proofs and slot allocation read them.
#[inline(always)]
fn owned_descriptor(addr: usize) -> Option<(&'static Descriptor, u64)> {
    owned_descriptor_by(addr, crate::tls_hot::thread_identity())
}

/// [`owned_descriptor`] for the heap of `owner` (a [`crate::tls_hot::thread_identity`]
/// value), passed rather than read from the calling thread: a copying minor
/// classifies with its mutator's identity, the same compare against an
/// operand (R-HEAP-CONTEXT), so the classification is the heap's and not the
/// thread's that runs it.
#[inline(always)]
fn owned_descriptor_by(addr: usize, owner: usize) -> Option<(&'static Descriptor, u64)> {
    let r = existing()?;
    let d = r.descriptor(r.slot(addr)?);
    let word = d.publication.load(SeqCst);
    if word & (MAPPED | UPDATING) != MAPPED {
        return None;
    }
    if d.thread.load(SeqCst) != owner {
        return None;
    }
    Some((d, word))
}

/// Who owns the active region containing `addr`, from its descriptor alone.
/// `None` when the address is outside the reservation, or its region is not a
/// published live space. The heap and its collector belong to the native
/// thread that published the space (the same identity `owned_descriptor`
/// checks); the descriptor's agent tag is not consulted, so a zero-copy
/// transferred cell or a pump thread's allocation is never this collector's.
#[inline(always)]
pub(crate) fn region_ownership(addr: usize) -> Option<RegionOwnership> {
    let r = existing()?;
    let d = r.descriptor(r.slot(addr)?);
    let word = d.publication.load(SeqCst);
    if word & (MAPPED | UPDATING) != MAPPED || decode_space(word) == HeapSpace::Unknown {
        return None;
    }
    Some(
        if d.thread.load(SeqCst) == crate::tls_hot::thread_identity() {
            RegionOwnership::Current
        } else {
            RegionOwnership::OtherHeap
        },
    )
}

#[inline(always)]
pub(crate) fn owned_generation(addr: usize) -> Option<HeapGeneration> {
    let (d, word) = owned_descriptor(addr)?;
    Some(generation_for_space(resolve(d, word, addr).0))
}

/// Kind bits of a page-heap slot (no `Kind`: the page heap maps whole slots
/// and keeps its own header in them).
const PAGED_KIND: u64 = 6 << 8;

/// The space an address has for a caller: a block's own, or for a page-heap
/// slot the generation of the cell slot that holds `addr` (old cell: `Old`,
/// other cell: `NurseryEden`, page or region header and free page: `Unknown`).
/// The flag is "large storage".
#[inline(always)]
fn resolve(d: &Descriptor, word: u64, addr: usize) -> (HeapSpace, bool) {
    let space = decode_space(word);
    if space != HeapSpace::Paged {
        return (space, (word >> 8) & 15 == 3);
    }
    match crate::pheap::slot_at(d.base.load(SeqCst), addr) {
        Some((true, large)) => (HeapSpace::Old, large),
        Some((false, large)) => (HeapSpace::NurseryEden, large),
        None => (HeapSpace::Unknown, false),
    }
}

/// The page-heap mapping of the calling thread that holds `addr`: its first
/// slot and its number of slots.
#[inline(always)]
pub(crate) fn paged_span(addr: usize) -> Option<(usize, usize)> {
    let (d, word) = owned_descriptor(addr)?;
    if decode_space(word) != HeapSpace::Paged {
        return None;
    }
    let base = d.base.load(SeqCst);
    Some((base, (d.end.load(SeqCst) - base) / ALIGN))
}

/// [`paged_span`] without the length: the first slot of the calling thread's
/// page-heap mapping that holds `addr` (the collector's edge step, which
/// needs only "inside one region or beyond it").
#[inline(always)]
pub(crate) fn paged_base(addr: usize) -> Option<usize> {
    let (d, word) = owned_descriptor(addr)?;
    if decode_space(word) != HeapSpace::Paged {
        return None;
    }
    Some(d.base.load(SeqCst))
}

/// What [`paged_base`] reads that is the same for every address: the
/// reservation's bounds and descriptor table (fields of the one `Reservation`,
/// written once when it is reserved and never again) and the calling thread's
/// identity. A collector step reads them once and probes every edge with them
/// in registers; the descriptor's publication word, owner thread and base are
/// still read per address.
#[derive(Clone, Copy)]
pub(crate) struct PagedProbe {
    base: usize,
    len: usize,
    descriptors: usize,
    owner: usize,
}

impl PagedProbe {
    /// The reservation was there when this probe was read: every answer comes from its
    /// descriptors.
    #[inline(always)]
    pub(crate) fn reads_descriptors(&self) -> bool {
        self.len != 0
    }
    /// Nothing read yet: every probe asks [`paged_base`].
    pub(crate) const UNREAD: Self = Self {
        base: 0,
        len: 0,
        descriptors: 0,
        owner: 0,
    };
    #[inline(always)]
    pub(crate) fn read() -> Self {
        let owner = crate::tls_hot::thread_identity();
        match existing() {
            Some(r) => Self {
                base: r.base,
                len: r.len,
                descriptors: r.descriptors,
                owner,
            },
            None => Self {
                base: 0,
                len: 0,
                descriptors: 0,
                owner,
            },
        }
    }

    /// [`paged_base`] of `addr`, the same tests in the same order. A probe
    /// read before the reservation existed (`len == 0`) asks `paged_base`.
    #[inline(always)]
    pub(crate) fn paged_base(&self, addr: usize) -> Option<usize> {
        let relative = addr.wrapping_sub(self.base);
        if relative >= self.len {
            return if self.len == 0 {
                paged_base_unprobed(addr)
            } else {
                None
            };
        }
        // In range of the reservation: the slot's descriptor is mapped (see
        // `Reservation::descriptor`).
        let d = unsafe {
            &*((self.descriptors + (relative >> 21) * std::mem::size_of::<Descriptor>())
                as *const Descriptor)
        };
        let word = d.publication.load(SeqCst);
        if word & (MAPPED | UPDATING) != MAPPED {
            return None;
        }
        if d.thread.load(SeqCst) != self.owner {
            return None;
        }
        if decode_space(word) != HeapSpace::Paged {
            return None;
        }
        Some(d.base.load(SeqCst))
    }
}

#[cold]
#[inline(never)]
fn paged_base_unprobed(addr: usize) -> Option<usize> {
    paged_base(addr)
}

/// Map `n` whole zeroed slots for the calling thread's page heap. 0 when the
/// reservation has no room.
pub(crate) fn map_paged(n: usize) -> usize {
    unsafe { map_with(PAGED_KIND | space_bits(HeapSpace::Paged), 0, n * ALIGN) as usize }
}

/// Counterpart of [`map_paged`]. No lookup finds the slots any more; their
/// memory goes back beside the program ([`release_retired`]).
pub(crate) fn unmap_paged(base: usize, n: usize) {
    let r = existing().expect("region reservation missing");
    {
        let _guard = r.allocation.lock().unwrap_or_else(|e| e.into_inner());
        unsafe { r.retire(base, n * ALIGN, LEAVING) };
    }
    crate::gc::give_back::hand_over(base, n);
}

/// The memory of slots [`unmap_paged`] retired goes back to the system, and the
/// slots are free. Any thread; the caller took them from `gc::give_back`.
///
/// `mmap` over a range drops its pages with the address space locked for
/// writing, and a page fault or a mapping of the program waits for that. So the
/// pages go first, a region at a time, under the lock that page faults share.
pub(crate) fn release_retired(base: usize, n: usize) {
    let r = existing().expect("region reservation missing");
    #[cfg(unix)]
    for i in 0..n {
        unsafe { os::discard(base + i * ALIGN, ALIGN) };
    }
    assert!(
        unsafe { os::decommit(base, n * ALIGN) },
        "region retirement failed"
    );
    let first = r.slot(base).expect("foreign region free");
    for index in first..first + n {
        r.descriptor(index).publication.store(serial(), SeqCst);
    }
}

#[inline(always)]
pub(crate) fn owned_space(addr: usize) -> Option<(HeapSpace, usize, *mut u64)> {
    let (d, word) = owned_descriptor(addr)?;
    let space = resolve(d, word, addr).0;
    (space != HeapSpace::Unknown).then(|| {
        (
            space,
            d.base.load(SeqCst),
            d.starts.load(SeqCst) as *mut u64,
        )
    })
}

/// The base [`owned_space`] names, for a caller that does not ask which space:
/// on the page heap the geometry of the page answers, no bit of the cell.
#[inline(always)]
pub(crate) fn owned_cell_base(addr: usize) -> Option<usize> {
    let (d, word) = owned_descriptor(addr)?;
    let base = d.base.load(SeqCst);
    let holds = match decode_space(word) {
        HeapSpace::Paged => crate::pheap::is_cell_slot(base, addr),
        space => space != HeapSpace::Unknown,
    };
    holds.then_some(base)
}

/// The remembered bitmap of the owned old block containing `addr`:
/// `(block base, W, bitmap)`. Address arithmetic only: the descriptor slot by
/// `(addr - base) >> 21`, a non-zero `remembered` (which implies a mapped Old
/// or PromotedYoung space with metadata), and the owner thread.
#[inline(always)]
pub(crate) fn owned_remembered(addr: usize) -> Option<(usize, usize, *mut u64)> {
    if !crate::arena::BLOCKS {
        return None;
    }
    let r = existing()?;
    let d = r.descriptor(r.slot(addr)?);
    let rs = d.remembered.load(SeqCst);
    if rs == 0 || d.thread.load(SeqCst) != crate::tls_hot::thread_identity() {
        return None;
    }
    Some((
        d.base.load(SeqCst),
        d.remembered_words.load(SeqCst),
        rs as *mut u64,
    ))
}

/// Collector-only query. The barrier's age decoder remains unchanged.
/// The storage facts of `owner`'s heap at `addr` (see [`owned_descriptor_by`]).
#[inline(always)]
pub(crate) fn owned_storage_by(
    addr: usize,
    owner: usize,
) -> Option<(HeapSpace, usize, *mut u64, bool)> {
    let (d, word) = owned_descriptor_by(addr, owner)?;
    let (space, large) = resolve(d, word, addr);
    (space != HeapSpace::Unknown).then(|| {
        (
            space,
            d.base.load(SeqCst),
            d.starts.load(SeqCst) as *mut u64,
            large,
        )
    })
}

pub(crate) fn owned_uniform_generation(base: usize, end: usize) -> Option<HeapGeneration> {
    let (d, word) = owned_descriptor(base)?;
    // A page-heap slot has no generation of its own.
    (decode_space(word) != HeapSpace::Paged && end > base && end <= d.end.load(SeqCst))
        .then(|| generation_for_space(decode_space(word)))
}

#[derive(Clone, Copy, Debug)]
#[allow(dead_code)] // Complete classifier result; phase 1 consumers use a subset.
pub(crate) struct Snapshot {
    pub(crate) base: usize,
    pub(crate) end: usize,
    pub(crate) owner: u64,
    pub(crate) thread: usize,
    pub(crate) incarnation: u64,
    pub(crate) space: HeapSpace,
    pub(crate) kind: u8,
    pub(crate) starts: usize,
    pub(crate) payload_cells: bool,
}
impl Snapshot {
    #[allow(dead_code)] // Phase 1 lifetime-token API
    pub(crate) fn generation(self) -> HeapGeneration {
        generation_for_space(self.space)
    }
    /// Revalidate an explicit token. Bare addresses identify the new tenant.
    #[allow(dead_code)] // Phase 1 lifetime-token API, exercised by ABA tests.
    pub(crate) fn is_current(self, addr: usize) -> bool {
        classify(addr).is_some_and(|now| {
            now.incarnation == self.incarnation
                && now.base == self.base
                && now.end == self.end
                && now.owner == self.owner
        })
    }

    #[allow(dead_code)] // Phase 1 lifetime-token API
    pub(crate) fn is_current_thread(self) -> bool {
        self.thread == crate::tls_hot::thread_identity()
    }
}
#[inline]
pub(crate) fn classify(addr: usize) -> Option<Snapshot> {
    classify_between(addr, || {})
}
#[inline(always)]
fn classify_between(addr: usize, between: impl FnOnce()) -> Option<Snapshot> {
    #[cfg(test)]
    SNAPSHOT_READS.fetch_add(1, SeqCst);
    let r = existing()?;
    let d = r.descriptor(r.slot(addr)?);
    let first = d.publication.load(SeqCst);
    if first & (MAPPED | UPDATING) != MAPPED {
        return None;
    }
    // One per-cell lookup for both `space` and `kind`.
    let resolved = resolve(d, first, addr);
    let snapshot = Snapshot {
        base: d.base.load(SeqCst),
        end: d.end.load(SeqCst),
        owner: d.owner.load(SeqCst),
        thread: d.thread.load(SeqCst),
        incarnation: d.incarnation.load(SeqCst),
        space: resolved.0,
        // A page-heap slot answers per cell, as `space` does: a large run is
        // large storage (3), an old cell lies in old storage (2), any other
        // cell in young storage (1). Headers and free pages keep the paged
        // kind, which no caller admits as the home of a cell.
        kind: match resolved {
            (_, true) => 3,
            (HeapSpace::Old, _) if first & (15 << 8) == PAGED_KIND => 2,
            (HeapSpace::NurseryEden, _) if first & (15 << 8) == PAGED_KIND => 1,
            _ => ((first >> 8) & 15) as u8,
        },
        starts: d.starts.load(SeqCst),
        payload_cells: d.payload_cells.load(SeqCst) != 0,
    };
    #[cfg(test)]
    let snapshot = if sabotaged("incarnation") {
        Snapshot {
            incarnation: 0,
            ..snapshot
        }
    } else {
        snapshot
    };
    between();
    let second = d.publication.load(SeqCst);
    #[cfg(test)]
    let second = if sabotaged("version") { first } else { second };
    (first == second && addr >= snapshot.base && addr < snapshot.end).then_some(snapshot)
}
/// The end of the live mapping that holds `addr`, of
/// any thread, if `addr` lies where a cell can: a block of a cell kind, or on
/// the page heap a cell slot (page geometry only; the cell's bits and its
/// generation are not read). The same publication protocol as [`classify`].
pub(crate) fn cell_extent_end(addr: usize) -> Option<usize> {
    let r = existing()?;
    let d = r.descriptor(r.slot(addr)?);
    let first = d.publication.load(SeqCst);
    if first & (MAPPED | UPDATING) != MAPPED {
        return None;
    }
    let (base, end) = (d.base.load(SeqCst), d.end.load(SeqCst));
    if addr < base || addr >= end {
        return None;
    }
    let cell = if decode_space(first) == HeapSpace::Paged {
        crate::pheap::is_cell_slot(base, addr)
    } else {
        (1..=3).contains(&((first >> 8) & 15))
    };
    (cell && d.publication.load(SeqCst) == first).then_some(end)
}
pub(crate) fn contains(addr: usize, len: usize) -> bool {
    let Some(end) = addr.checked_add(len) else {
        return false;
    };
    #[cfg(test)]
    if sabotaged("range") {
        return true;
    }
    classify(addr).is_some_and(|s| end <= s.end)
}
// Inlined into every caller: the ordinary block refill and the dedicated leaf
// allocator each carry the same body, as the refill alone did before leaves.
#[inline(always)]
pub(super) unsafe fn map(kind: Kind, mapped: usize) -> *mut u8 {
    map_with(kind_bits(kind), META, mapped)
}

/// Map `mapped` bytes of whole slots; the extent's usable start is `meta`
/// bytes in. `bits`: the kind (and for the page heap the space) of the slots.
unsafe fn map_with(bits: u64, meta: usize, mapped: usize) -> *mut u8 {
    let Some(r) = initialized() else {
        return std::ptr::null_mut();
    };
    let _guard = r.allocation.lock().unwrap_or_else(|e| e.into_inner());
    let count = mapped / ALIGN;
    if count == 0 || count > r.len / ALIGN {
        return std::ptr::null_mut();
    }
    // Fresh slots (wasm) are zeroed and accessible.
    let mut found = r.free_run(count);
    if found.is_none() && crate::gc::give_back::regions_now() {
        found = r.free_run(count);
    }
    let (first, fresh) = match found {
        Some(first) => (first, false),
        None => match r.grow(count) {
            Some(first) => (first, true),
            None => return std::ptr::null_mut(),
        },
    };
    let base = r.base + first * ALIGN;
    #[cfg(test)]
    let forced = FORCE_COMMIT_FAILURE.with(|f| f.replace(false));
    #[cfg(not(test))]
    let forced = false;
    let committed = if forced {
        // Model a kernel that unmaps the old range before the commit
        // check fails: the reservation is left with a hole.
        #[cfg(test)]
        os::test_drop(base, mapped);
        false
    } else {
        fresh || os::commit(base, mapped)
    };
    if !committed {
        // Before Linux 6.12, a failed MAP_FIXED may already have unmapped
        // the reserved range. Put the uncommitted reservation back, or a
        // foreign mapping could land in the hole and a later map() would
        // replace it.
        #[cfg(test)]
        if sabotaged("restore") {
            return std::ptr::null_mut();
        }
        assert!(
            os::decommit(base, mapped),
            "region reservation restore failed"
        );
        return std::ptr::null_mut();
    }
    // The descriptor names the usable start: the in-band metadata
    // (`META` bytes at `base`) belongs to the block, not to its space.
    let data = (base + meta) as *mut u8;
    let incarnation = serial();
    for index in first..first + count {
        let d = r.descriptor(index);
        d.publication.store(UPDATING, SeqCst);
        d.base.store(data as usize, SeqCst);
        d.end.store(base + mapped, SeqCst);
        d.owner.store(crate::agent::current_agent(), SeqCst);
        d.thread.store(crate::tls_hot::thread_identity(), SeqCst);
        d.incarnation.store(incarnation, SeqCst);
        d.starts.store(0, SeqCst);
        d.remembered.store(0, SeqCst);
        d.payload_cells.store(0, SeqCst);
        #[cfg(test)]
        if sabotaged("publish") {
            continue;
        }
        d.publication.store(serial() | bits | MAPPED, SeqCst);
    }
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    crate::snap_census::region_mapped(base, mapped);
    data
}
/// `[base, base + len)` of the reservation's payload (empty before it
/// exists). The SNAP census sizes its page map with it.
#[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
pub(crate) fn payload_bounds() -> (usize, usize) {
    initialized().map_or((0, 0), |r| (r.base, r.base + r.len))
}

/// Every mapped region, `[base, end)`, once each.
#[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
pub(crate) fn for_each_mapped(mut f: impl FnMut(usize, usize)) {
    let Some(r) = existing() else {
        return;
    };
    let mut slot = 0;
    while slot < r.len / ALIGN {
        let d = r.descriptor(slot);
        if d.publication.load(SeqCst) & MAPPED != 0 {
            let (base, end) = (d.base.load(SeqCst), d.end.load(SeqCst));
            f(base, end);
            slot = (end - r.base).div_ceil(ALIGN).max(slot + 1);
        } else {
            slot += 1;
        }
    }
}

pub(super) unsafe fn unmap(data: *mut u8, mapped: usize) {
    unmap_with(data, META, mapped)
}

unsafe fn unmap_with(data: *mut u8, meta: usize, mapped: usize) {
    let r = existing().expect("region reservation missing");
    let _guard = r.allocation.lock().unwrap_or_else(|e| e.into_inner());
    r.retire(data as usize, mapped, 0);
    let base = data.sub(meta);
    assert!(
        os::decommit(base as usize, mapped),
        "region retirement failed"
    );
}
/// Existing register/retag/remove funnel owns active presence. Pool backing
/// remains mapped while active space/bitmap facts disappear. A live space
/// belongs to the thread that registers it, as the per-thread map did: a
/// block mapped by one thread can be handed to another (the from-space
/// quarantine ring is process-wide), and the new holder must classify it.
pub(crate) fn set_space(base: usize, len: usize, space: HeapSpace, starts: Option<usize>) -> bool {
    set_space_with_kind(base, len, space, starts, None)
}

pub(crate) fn set_space_with_kind(
    base: usize,
    len: usize,
    space: HeapSpace,
    starts: Option<usize>,
    explicit_kind: Option<Kind>,
) -> bool {
    let Some(r) = existing() else {
        return false;
    };
    let Some(first) = r.slot(base) else {
        return false;
    };
    // Slots of the whole extent: the usable start is META past its base.
    let count = (len + META).div_ceil(ALIGN);
    assert!(
        count <= r.len / ALIGN - first,
        "region metadata outside reservation"
    );
    let _guard = r.allocation.lock().unwrap_or_else(|e| e.into_inner());
    for index in first..first + count {
        let d = r.descriptor(index);
        let before = d.publication.load(SeqCst);
        assert!(before & MAPPED != 0 && d.base.load(SeqCst) == base);
        d.publication.store(before | UPDATING, SeqCst);
        d.remembered.store(0, SeqCst);
        if let Some(starts) = starts {
            d.starts.store(starts, SeqCst);
        }
        #[cfg(test)]
        let adopt = !sabotaged("adopt");
        #[cfg(not(test))]
        let adopt = true;
        if adopt && space != HeapSpace::Unknown {
            d.owner.store(crate::agent::current_agent(), SeqCst);
            d.thread.store(crate::tls_hot::thread_identity(), SeqCst);
        }
        let kind = explicit_kind.unwrap_or_else(|| {
            if (before >> 8) & 15 == 3 {
                Kind::LargeObject
            } else {
                super::kind_for(generation_for_space(space), len)
            }
        });
        let starts = d.starts.load(SeqCst);
        // The block owns a remembered bitmap exactly while it is old; it is
        // mapped (or unmapped) here, before the space is published.
        // `[W | rs | starts (W)]`: W and rs precede `starts`.
        let rs = unsafe { super::super::remembered_slots::sync_remembered_bitmap(starts, space) };
        if !rs.is_null() {
            let words = unsafe { *(starts as *const u64).sub(2) } as usize;
            d.remembered_words.store(words, SeqCst);
            d.remembered.store(rs as usize, SeqCst);
        }
        d.publication.store(
            serial() | MAPPED | kind_bits(kind) | space_bits(space),
            SeqCst,
        );
    }
    true
}
pub(crate) fn note_payload_cell(addr: usize) {
    #[cfg(test)]
    if sabotaged("payload_cells") {
        return;
    }
    // The owner holds the allocation live across this call. An oversized
    // ArenaBlock has several slot records, all describing the same block.
    // Its summary must be visible through every one of those records.
    if let (Some(r), Some((d, _))) = (existing(), owned_descriptor(addr)) {
        let first = r
            .slot(d.base.load(SeqCst))
            .expect("owned extent outside reservation");
        for slot in first..first + (d.end.load(SeqCst) - d.base.load(SeqCst)).div_ceil(ALIGN) {
            r.descriptor(slot).payload_cells.store(1, SeqCst);
        }
    }
}
#[cfg(test)]
fn sabotaged(mode: &str) -> bool {
    std::env::var("PERRY_R2_SABOTAGE").is_ok_and(|value| value == mode)
}
#[cfg(test)]
thread_local! {
    static FORCE_COMMIT_FAILURE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}
// The fixtures model Linux mappings (`MAP_FIXED_NOREPLACE`, rlimits).
#[cfg(all(test, target_os = "linux"))]
mod tests;
