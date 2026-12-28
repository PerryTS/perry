//! One reservation; descriptors remain readable after payload retirement.
//! Classification copies facts, never pins payload or remote bitmap storage.
use super::{ALIGN, Kind, META};
use crate::arena::{HeapGeneration, HeapSpace, RegionOwnership};
use std::sync::atomic::{AtomicPtr, AtomicU64, AtomicUsize, Ordering::SeqCst};
use std::sync::{Mutex, OnceLock};
const MAX_PAYLOAD: usize = 1 << 40;
const MIN_PAYLOAD: usize = 16 * ALIGN;
const MAPPED: u64 = 1;
const UPDATING: u64 = 2;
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
        Kind::OldBlock | Kind::CollectingHolder => 2,
        Kind::LargeObject => 3,
        Kind::ByteStore => 4,
        Kind::Payload => 5,
    }) << 8
}
fn initial_payload_len(limit: Option<libc::rlim_t>) -> usize {
    #[cfg(test)]
    if sabotaged("sizing") {
        return MAX_PAYLOAD;
    }
    let len = match limit {
        Some(limit) if limit != libc::RLIM_INFINITY => MAX_PAYLOAD.min((limit / 4) as usize),
        _ => MAX_PAYLOAD,
    };
    len & !(ALIGN - 1)
}

#[cfg(test)]
static SNAPSHOT_READS: AtomicUsize = AtomicUsize::new(0);

impl Reservation {
    unsafe fn reserve() -> Option<Box<Self>> {
        let mut limit = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        let limit = (libc::getrlimit(libc::RLIMIT_AS, &mut limit) == 0).then_some(limit.rlim_cur);
        let mut len = initial_payload_len(limit);
        while len >= MIN_PAYLOAD {
            let prefix =
                (len / ALIGN * std::mem::size_of::<Descriptor>() + ALIGN - 1) & !(ALIGN - 1);
            let total = prefix + len;
            let raw = libc::mmap(
                std::ptr::null_mut(),
                total + ALIGN,
                libc::PROT_NONE,
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_NORESERVE,
                -1,
                0,
            );
            if raw == libc::MAP_FAILED {
                len = (len / 2) & !(ALIGN - 1);
                continue;
            }
            let address = raw as usize;
            let aligned = (address + ALIGN - 1) & !(ALIGN - 1);
            let before = aligned - address;
            if before != 0 {
                assert_eq!(libc::munmap(raw, before), 0);
            }
            let after = ALIGN - before;
            if after != 0 {
                assert_eq!(libc::munmap((aligned + total) as *mut _, after), 0);
            }
            let committed = libc::mmap(
                aligned as *mut _,
                prefix,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_FIXED | libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_NORESERVE,
                -1,
                0,
            );
            if committed == libc::MAP_FAILED {
                assert_eq!(libc::munmap(aligned as *mut _, total), 0);
                len = (len / 2) & !(ALIGN - 1);
                continue;
            }
            super::advise_thp(committed, prefix, libc::MADV_NOHUGEPAGE);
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
    fn slot(&self, addr: usize) -> Option<usize> {
        let relative = addr.wrapping_sub(self.base);
        (relative < self.len).then_some(relative >> 21)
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

/// Counterpart of [`map_paged`].
pub(crate) fn unmap_paged(base: usize, n: usize) {
    unsafe { unmap_with(base as *mut u8, 0, n * ALIGN) }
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

/// The remembered bitmap of the owned old block containing `addr`:
/// `(block base, W, bitmap)`. Address arithmetic only: the descriptor slot by
/// `(addr - base) >> 21`, a non-zero `remembered` (which implies a mapped Old
/// or PromotedYoung space with metadata), and the owner thread.
#[inline(always)]
pub(crate) fn owned_remembered(addr: usize) -> Option<(usize, usize, *mut u64)> {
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

/// R-EXACT-EDGE: the published space of the region of `owner`'s heap at
/// `addr`, unless that region is a large extent. The publication word alone
/// answers: a caller that holds an object start needs neither the base guard
/// nor the start bits [`owned_storage_by`] hands out.
#[inline(always)]
pub(crate) fn owned_small_space_by(addr: usize, owner: usize) -> Option<HeapSpace> {
    let (d, word) = owned_descriptor_by(addr, owner)?;
    let (space, large) = resolve(d, word, addr);
    (!large && space != HeapSpace::Unknown).then_some(space)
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
    // EXPERIMENT B STEP V-B: one per-cell lookup for both `space` and `kind`.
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
/// EXPERIMENT B STEP V-B: the end of the live mapping that holds `addr`, of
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
    let mut first = 0;
    let mut run = 0;
    for slot in 0..r.len / ALIGN {
        let d = r.descriptor(slot);
        if d.publication.load(SeqCst) & MAPPED != 0 {
            run = 0;
            continue;
        }
        if run == 0 {
            first = slot;
        }
        run += 1;
        if run != count {
            continue;
        }
        let base = r.base + first * ALIGN;
        #[cfg(test)]
        let forced = FORCE_COMMIT_FAILURE.with(|f| f.replace(false));
        #[cfg(not(test))]
        let forced = false;
        let data = if forced {
            // Model a kernel that unmaps the old range before the commit
            // check fails: the reservation is left with a hole.
            libc::munmap(base as *mut _, mapped);
            libc::MAP_FAILED
        } else {
            libc::mmap(
                base as *mut _,
                mapped,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_FIXED | libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
                -1,
                0,
            )
        };
        if data == libc::MAP_FAILED {
            // Before Linux 6.12, a failed MAP_FIXED may already have unmapped
            // the reserved range. Put the uncommitted reservation back, or a
            // foreign mapping could land in the hole and a later map() would
            // replace it.
            #[cfg(test)]
            if sabotaged("restore") {
                return std::ptr::null_mut();
            }
            let restored = libc::mmap(
                base as *mut _,
                mapped,
                libc::PROT_NONE,
                libc::MAP_FIXED | libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_NORESERVE,
                -1,
                0,
            );
            assert_eq!(
                restored, base as *mut _,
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
        return data;
    }
    std::ptr::null_mut()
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
    let first = r.slot(data as usize).expect("foreign region free");
    assert!(
        mapped / ALIGN <= r.len / ALIGN - first,
        "region free outside reservation"
    );
    for index in first..first + mapped / ALIGN {
        let d = r.descriptor(index);
        assert_eq!(d.base.load(SeqCst), data as usize);
        #[cfg(test)]
        if sabotaged("retire") {
            continue;
        }
        d.remembered.store(0, SeqCst);
        d.publication.store(serial(), SeqCst);
    }
    let base = data.sub(meta);
    let replacement = libc::mmap(
        base.cast(),
        mapped,
        libc::PROT_NONE,
        libc::MAP_FIXED | libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_NORESERVE,
        -1,
        0,
    );
    assert_eq!(replacement, base.cast(), "region retirement failed");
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
#[cfg(test)]
mod tests;
