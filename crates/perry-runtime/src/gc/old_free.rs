//! Old-generation hole free list (#7437).
//!
//! Old-gen allocation was pure bump: a swept dead old object stayed dead
//! capacity until its *entire block* died, and a block with even one live
//! object never resets. A workload that promotes a large cohort and keeps
//! a scattered subset (every-64th node in the `12_large_live_set` ratchet
//! probe) therefore retained 105 MB of blocks for a ~1 MB live set — the
//! final full collection freed 87 MB of objects and reclaimed nothing,
//! because 49 of 50 blocks still held at least one live object. The same
//! mechanism is a large slice of tree.ts's old-gen churn high-water
//! (#7438): every dropped tree leaves holes in blocks pinned live by the
//! next tree's nodes.
//!
//! This module gives the old generation what the general arena has had
//! all along (`ARENA_FREE_LIST`): swept holes become reusable. Shape
//! differences are deliberate:
//!
//! - **Segregated fit with split, keyed by total (header-inclusive,
//!   padded) size.** A take uses the smallest listed size that holds the
//!   request: the object gets exactly the size it asked for at the hole's
//!   head and the rest is listed again as a hole. A hole whose rest would be
//!   too small to carry a link (8 bytes) is passed over, so `GcHeader::size`
//!   always equals what per-object promotion accounting
//!   (`old_page_account_promoted_object`) records. The rebuild walk merges
//!   adjacent dead cells into one hole, so a run of small deaths can take a
//!   larger object.
//! - **One chain per size, not one scanned list.** The pathological case
//!   has hundreds of thousands of holes; a per-allocation linear scan would
//!   put an O(holes) tax on every promotion. A take pops its size's head.
//! - **Intrusive, no per-hole side storage (#11505).** The list is threaded
//!   through the holes themselves: a listed hole's first payload word (the
//!   word right after its invalidated header) holds the user pointer of the
//!   next listed hole of the same size, `0` ending the chain. The only state
//!   outside the heap is one head per size class — a direct-indexed array for
//!   the small sizes promoted cohorts are made of, and a size -> head map for
//!   the rest, holding one entry per distinct size rather than one per hole.
//!   The earlier shape kept a `Vec` of hole addresses per size: every swept
//!   hole cost a push (plus that vector's growth reallocations), and every
//!   rebuild freed the vectors and grew them again.
//!
//!   The header stays exactly as `invalidate_dead_old_arena_header` left it
//!   (`obj_type == 0`, `size` intact), so everything that classifies a
//!   header sees the same dead hole it always did: the walkable-gated
//!   walkers skip `obj_type == 0` without reading the payload, the raw-header
//!   walker the rebuild uses reads headers only, address lookups reject
//!   `obj_type == 0`, and nothing traces a dead object's payload. Only the
//!   first payload word changes. A hole too small to carry the link (`size <
//!   OLD_FREE_MIN_HOLE`) is simply not listed.
//!
//! `OLD_ARENA_FREE_BYTES` tracks the total. It is deliberately NOT
//! subtracted from `OLD_GEN_IN_USE_BYTES` — that cache is defined (and
//! debug-asserted) as the sum of old block offsets, which hole reuse does
//! not change. Consumers that want old-generation pressure subtract
//! [`old_free_bytes`]. The live-allocation census used by
//! `process.memoryUsage().heapUsed` and major pacing excludes these holes at
//! collection time and observes later reuse through the decrease in this
//! counter; before this, dead-but-reusable bytes counted as pressure, so
//! reclaim kept re-firing full collections that could not lower the number it
//! was watching.
//!
//! Entries are only pushed for dead objects in blocks that still hold a
//! live object (fully-dead blocks go through block reclaim, which is
//! strictly better). A pushed entry's block can still die on a LATER
//! cycle, so every old-block reset/dealloc site must unlink the holes in
//! the range it is about to recycle ([`old_free_filter_range`]) BEFORE the
//! bytes are reused or released — the chain runs through those bytes, so a
//! hole left listed in a recycled block corrupts every chain it is on, not
//! just its own entry. Unlinking walks every chain, and a walk now chases
//! links through the heap instead of scanning a dense vector, so the rebuild
//! also records on each old block whether it listed a hole there
//! (`ArenaBlock::old_free_holes`); the reset sites filter only a block whose
//! bit is set, and every other dead block costs nothing.

use super::*;

/// A listed hole's link: the user pointer of the next hole of the same
/// size, stored in the hole's first payload word.
const OLD_FREE_LINK_BYTES: usize = std::mem::size_of::<usize>();

/// Smallest hole that can carry its link. Smaller holes stay dead capacity
/// until their block dies.
pub(super) const OLD_FREE_MIN_HOLE: usize = GC_HEADER_SIZE + OLD_FREE_LINK_BYTES;

/// Largest total size with a direct-indexed head. Sizes above it (and any
/// size that is not a multiple of 8) keep their head in the size -> head
/// map instead.
pub(super) const OLD_FREE_SMALL_MAX: usize = 2048;
const OLD_FREE_SMALL_CLASSES: usize = OLD_FREE_SMALL_MAX / 8 + 1;

// Collecting-holder holes use an allocation-class component in the existing
// head index. No second free list or per-owner storage is needed.
/// Per-size chain heads. A head is the user pointer of the most recently
/// listed hole of that size, `0` when none is listed. Every hole on a chain
/// has exactly the chain's size; a take finds the smallest listed size that
/// fits and splits it (segregated fit).
struct OldFreeHeads {
    small: [usize; OLD_FREE_SMALL_CLASSES],
    /// Bit `c` is set exactly when `small[c]` is non-zero, so a take finds
    /// the smallest fitting class without loading every head.
    small_nonempty: [u64; OLD_FREE_SMALL_WORDS],
    /// `(collecting holder, size)` -> head, ordered so a take can ask for the
    /// smallest size at or above its request.
    large: std::collections::BTreeMap<(bool, usize), usize>,
}

const OLD_FREE_SMALL_WORDS: usize = OLD_FREE_SMALL_CLASSES.div_ceil(64);

impl OldFreeHeads {
    fn new() -> Self {
        Self {
            small: [0; OLD_FREE_SMALL_CLASSES],
            small_nonempty: [0; OLD_FREE_SMALL_WORDS],
            large: std::collections::BTreeMap::new(),
        }
    }

    #[inline]
    fn small_class(total_size: usize) -> Option<usize> {
        (total_size <= OLD_FREE_SMALL_MAX && total_size.is_multiple_of(8)).then_some(total_size / 8)
    }

    /// List `hole` (a user pointer) on the chain of `total_size`.
    ///
    /// # Safety
    /// `hole` satisfies [`old_free_set_link`]'s contract.
    unsafe fn push(&mut self, hole: usize, total_size: usize, collecting_holder: bool) {
        let head = match Self::small_class(total_size).filter(|_| !collecting_holder) {
            Some(class) => {
                self.small_nonempty[class / 64] |= 1u64 << (class % 64);
                &mut self.small[class]
            }
            None => self
                .large
                .entry((collecting_holder, total_size))
                .or_insert(0),
        };
        old_free_set_link(hole, *head);
        *head = hole;
    }

    /// Forget every chain. The small heads are a fixed array, so a rebuild
    /// after warm-up allocates only for the large sizes it lists.
    fn clear(&mut self) {
        self.small.fill(0);
        self.small_nonempty.fill(0);
        self.large.clear();
    }

    /// Call `f(total_size, head)` for every non-empty chain, then forget the
    /// chains `f` emptied.
    fn for_each_chain(&mut self, mut f: impl FnMut(usize, &mut usize)) {
        for (class, head) in self.small.iter_mut().enumerate() {
            if *head != 0 {
                f(class * 8, head);
                if *head == 0 {
                    self.small_nonempty[class / 64] &= !(1u64 << (class % 64));
                }
            }
        }
        for (&(_, total_size), head) in self.large.iter_mut() {
            if *head != 0 {
                f(total_size, head);
            }
        }
        self.large.retain(|_, head| *head != 0);
    }

    /// Unlink the first hole `usable(header, size)` accepts from the smallest
    /// listed size that holds `total_size` and either fits it exactly or
    /// leaves a remainder that can be listed again. Returns `(hole, size)`.
    ///
    /// # Safety
    /// Every listed hole satisfies [`old_free_link`]'s contract.
    unsafe fn take_fit(
        &mut self,
        total_size: usize,
        collecting_holder: bool,
        mut usable: impl FnMut(usize, usize) -> bool,
    ) -> Option<(usize, usize)> {
        let fits = |size: usize| size == total_size || size >= total_size + OLD_FREE_MIN_HOLE;
        if let Some(first) = Self::small_class(total_size).filter(|_| !collecting_holder) {
            let mut word = first / 64;
            let mut bits = self.small_nonempty[word] & (u64::MAX << (first % 64));
            loop {
                while bits != 0 {
                    let class = word * 64 + bits.trailing_zeros() as usize;
                    bits &= bits - 1;
                    let size = class * 8;
                    if !fits(size) {
                        continue;
                    }
                    if let Some(hole) = take_from_chain(&mut self.small[class], size, &mut usable) {
                        if self.small[class] == 0 {
                            self.small_nonempty[word] &= !(1u64 << (class % 64));
                        }
                        return Some((hole, size));
                    }
                }
                word += 1;
                if word == OLD_FREE_SMALL_WORDS {
                    break;
                }
                bits = self.small_nonempty[word];
            }
        }
        let mut found = None;
        for (&(_, size), head) in self
            .large
            .range_mut((collecting_holder, total_size)..=(collecting_holder, usize::MAX))
        {
            if !fits(size) {
                continue;
            }
            if let Some(hole) = take_from_chain(head, size, &mut usable) {
                found = Some((hole, size));
                break;
            }
        }
        let (hole, size) = found?;
        if self.large.get(&(collecting_holder, size)) == Some(&0) {
            self.large.remove(&(collecting_holder, size));
        }
        Some((hole, size))
    }

    /// Unlink one hole of the largest listed (ordinary, not collecting-holder)
    /// size, if `fits(size)`. Returns `(hole, size)`. One chain pop: this is
    /// what a promotion extent costs, once per extent rather than per object.
    ///
    /// # Safety
    /// Every listed hole satisfies [`old_free_link`]'s contract.
    unsafe fn take_largest(&mut self, fits: impl Fn(usize) -> bool) -> Option<(usize, usize)> {
        let large = self
            .large
            .range((false, 0)..=(false, usize::MAX))
            .rev()
            .find(|(_, head)| **head != 0)
            .map(|(&(_, size), _)| size);
        let small = (0..OLD_FREE_SMALL_WORDS).rev().find_map(|word| {
            let bits = self.small_nonempty[word];
            (bits != 0).then(|| (word * 64 + 63 - bits.leading_zeros() as usize) * 8)
        });
        let mut any = |_: usize, _: usize| true;
        match (large, small) {
            (Some(size), small) if small.is_none_or(|small| size >= small) => {
                if !fits(size) {
                    return None;
                }
                let head = self.large.get_mut(&(false, size))?;
                let hole = take_from_chain(head, size, &mut any)?;
                if *head == 0 {
                    self.large.remove(&(false, size));
                }
                Some((hole, size))
            }
            (_, Some(size)) => {
                if !fits(size) {
                    return None;
                }
                let class = size / 8;
                let hole = take_from_chain(&mut self.small[class], size, &mut any)?;
                if self.small[class] == 0 {
                    self.small_nonempty[class / 64] &= !(1u64 << (class % 64));
                }
                Some((hole, size))
            }
            _ => None,
        }
    }
}

/// Unlink the first hole of the chain at `head` that `usable` accepts.
///
/// # Safety
/// Every hole on the chain satisfies [`old_free_link`]'s contract.
unsafe fn take_from_chain(
    head: &mut usize,
    size: usize,
    usable: &mut impl FnMut(usize, usize) -> bool,
) -> Option<usize> {
    let mut link: *mut usize = head;
    loop {
        let hole = *link;
        if hole == 0 {
            return None;
        }
        if usable(hole - GC_HEADER_SIZE, size) {
            *link = old_free_link(hole);
            return Some(hole);
        }
        link = hole as *mut usize;
    }
}

crate::perry_thread_local! {
    /// Size -> head of the intrusive chain of swept holes of exactly that
    /// size. The holes themselves carry the rest of each chain.
    static OLD_FREE_MAP: RefCell<OldFreeHeads> = RefCell::new(OldFreeHeads::new());
    static OLD_FREE_BYTES: super::TriggerInput<usize> = const { super::TriggerInput::new(0) };
    /// R-READING-THROUGH-SWEEP (TRIGFULL1): the bytes of the holes the sweep
    /// in progress stopped listing at its start
    /// ([`old_free_forget_until_rebuild`]) and has not listed again. They are
    /// still free in the heap (dead headers, nothing live), only not handed
    /// out, so the old reading subtracts them like listed holes. The rebuild
    /// that lists them again zeroes this in the same call.
    static OLD_FREE_FORGOTTEN_BYTES: super::TriggerInput<usize> = const { super::TriggerInput::new(0) };
    static OLD_FREE_NONEMPTY: Cell<bool> = const { Cell::new(false) };
    /// The copying minor's promotion extent `[cursor, end)`: one listed hole
    /// taken whole, which promotion bumps through (MINORPAUSE1 R3). Empty
    /// (`cursor == end`) outside a copying minor; see [`PromotionExtentScope`].
    static PROMOTION_EXTENT: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
}

/// Make `[header, header + size)` a dead hole to every header walker: the
/// shape `invalidate_dead_old_arena_header` leaves, with the size word set.
///
/// # Safety
/// The range lies inside a mapped old block and holds no live object.
#[inline]
unsafe fn write_hole_header(header: usize, size: usize) {
    let header = header as *mut GcHeader;
    (*header).obj_type = 0;
    (*header).gc_flags = 0;
    (*header)._reserved = 0;
    (*header).size = size as u32;
}

/// Can an extent with `room` bytes left take an object of `total_size`? The
/// split rule of [`OldFreeHeads::take_fit`]: exact, or a rest that can carry a
/// link, so the rest is always a listable hole.
#[inline]
fn extent_fits(room: usize, total_size: usize) -> bool {
    room == total_size || room >= total_size + OLD_FREE_MIN_HOLE
}

/// Place one promoted object of `total_size` (header-inclusive) bytes: a bump
/// in the promotion extent (MINORPAUSE1 R3).
///
/// The holes a full left only feed extents: the largest listed hole is taken
/// whole, survivors are laid out in it in copy order, and its rest goes back
/// on the list when it can no longer take the next survivor or the minor
/// ends. (A hole per object, `old_free_take`, would scatter consecutive
/// survivors over the heap.) `None` when no listed hole holds the object: the
/// caller bumps the old arena.
///
/// The rest of the extent carries a dead header after every bump, so the block
/// parses as objects plus holes at every point, exactly as after a split.
#[inline]
pub(crate) fn old_free_take_promoted(total_size: usize) -> Option<usize> {
    let (mut cursor, mut end) = PROMOTION_EXTENT.with(Cell::get);
    if !extent_fits(end - cursor, total_size) {
        (cursor, end) = promotion_extent_next(cursor, end, total_size)?;
    }
    let next = cursor + total_size;
    if next != end {
        // SAFETY: `[next, end)` is the unused rest of a hole this extent owns.
        unsafe { write_hole_header(next, end - next) };
    }
    PROMOTION_EXTENT.with(|c| c.set((next, end)));
    let user = cursor + GC_HEADER_SIZE;
    crate::snap_census::birth_user(user, total_size);
    Some(user)
}

/// Take the largest listed hole as the next extent if it holds `total_size`,
/// and list the current extent's rest. The current extent stays when no
/// listed hole holds the object (the object then bumps the old arena).
#[cold]
#[inline(never)]
fn promotion_extent_next(cursor: usize, end: usize, total_size: usize) -> Option<(usize, usize)> {
    if !OLD_FREE_NONEMPTY.with(Cell::get) {
        return None;
    }
    let (hole, size) = OLD_FREE_MAP.with(|m| {
        // SAFETY: every listed hole is in a mapped old block.
        unsafe {
            m.borrow_mut()
                .take_largest(|size| extent_fits(size, total_size))
        }
    })?;
    OLD_FREE_BYTES.with(|c| c.set(c.get().saturating_sub(size)));
    // After the take, so the rest is not handed straight back as the extent.
    promotion_extent_list_rest(cursor, end);
    old_free_sync_nonempty();
    let start = hole - GC_HEADER_SIZE;
    Some((start, start + size))
}

/// List an extent's unused rest `[cursor, end)` as a hole. Its dead header was
/// written by the last bump.
fn promotion_extent_list_rest(cursor: usize, end: usize) {
    if end > cursor {
        old_free_push(cursor + GC_HEADER_SIZE, end - cursor, false);
    }
}

/// Close the promotion extent: its rest goes back on the hole list.
pub(crate) fn old_free_close_promotion_extent() {
    let (cursor, end) = PROMOTION_EXTENT.with(|c| c.replace((0, 0)));
    promotion_extent_list_rest(cursor, end);
}

/// Forget the promotion extent if `drop(header, size)` selects its rest (a
/// block reset or defrag filter over its range). The rest was not counted in
/// [`old_free_bytes`], so nothing is subtracted.
fn promotion_extent_drop_where(drop: &mut impl FnMut(usize, usize) -> bool) {
    let (cursor, end) = PROMOTION_EXTENT.with(Cell::get);
    if end > cursor && drop(cursor, end - cursor) {
        PROMOTION_EXTENT.with(|c| c.set((0, 0)));
    }
}

/// The lifetime of the promotion extent: one copying minor. The extent never
/// lives across mutator time, so no sweep can merge or recycle its rest while
/// it is open; dropping the scope lists the rest.
pub(crate) struct PromotionExtentScope(());

impl PromotionExtentScope {
    pub(crate) fn open() -> Self {
        Self(())
    }
}

impl Drop for PromotionExtentScope {
    fn drop(&mut self) {
        old_free_close_promotion_extent();
    }
}

/// Read a listed hole's link.
///
/// # Safety
/// `hole` is the user pointer of a hole currently on the list: its block is
/// mapped and not yet recycled (the reset sites unlink before recycling),
/// and it is at least [`OLD_FREE_MIN_HOLE`] bytes, so the link word lies
/// inside it.
#[inline]
unsafe fn old_free_link(hole: usize) -> usize {
    *(hole as *const usize)
}

/// Write a hole's link. Same contract as [`old_free_link`]; the word is dead
/// payload, so the store needs no barrier and nothing else reads it.
#[inline]
unsafe fn old_free_set_link(hole: usize, next: usize) {
    *(hole as *mut usize) = next;
}

/// Unlink every hole in the chain at `head` for which `keep` returns false,
/// returning how many were unlinked. `keep` receives the hole's header
/// address.
///
/// # Safety
/// Every hole on the chain satisfies [`old_free_link`]'s contract.
unsafe fn old_free_retain_chain(head: &mut usize, mut keep: impl FnMut(usize) -> bool) -> usize {
    let mut removed = 0usize;
    // `link` is the word that points at `hole`: the head, then each kept
    // hole's own link word.
    let mut link: *mut usize = head;
    loop {
        let hole = *link;
        if hole == 0 {
            return removed;
        }
        let next = old_free_link(hole);
        if keep(hole - GC_HEADER_SIZE) {
            link = hole as *mut usize;
        } else {
            *link = next;
            removed += 1;
        }
    }
}

fn old_free_sync_nonempty() {
    let nonempty = OLD_FREE_BYTES.with(TriggerInput::get) != 0;
    OLD_FREE_NONEMPTY.with(|c| c.set(nonempty));
}

/// Total bytes currently sitting in reusable old-gen holes: the listed holes,
/// the ones an allocation can take now.
pub(crate) fn old_free_bytes() -> usize {
    OLD_FREE_BYTES.with(TriggerInput::get)
}

/// R-READING-THROUGH-SWEEP (TRIGFULL1): every old-gen hole byte that is free
/// in the heap: the listed holes plus the ones a running sweep forgot until
/// its rebuild. What old-gen holds that is not live; the old reading
/// (`old_gen_reclaimable_pressure_bytes`) subtracts this, so the forget at
/// sweep start does not move it. Allocation decisions read
/// [`old_free_bytes`]: a forgotten hole cannot be handed out.
/// T3b: bytes of a hole written outside a sweep: free, counted, not handed
/// out until the next rebuild lists it.
pub(crate) fn old_free_note_unlisted(bytes: usize) {
    OLD_FREE_FORGOTTEN_BYTES.with(|c| c.set(c.get().saturating_add(bytes)));
}

pub(crate) fn old_free_heap_bytes() -> usize {
    #[cfg(test)]
    if FORGOTTEN_UNCOUNTED_SABOTAGED.with(Cell::get) {
        return OLD_FREE_BYTES.with(TriggerInput::get);
    }
    OLD_FREE_BYTES
        .with(TriggerInput::get)
        .saturating_add(OLD_FREE_FORGOTTEN_BYTES.with(TriggerInput::get))
}

#[cfg(test)]
thread_local! {
    /// Twin of R-READING-THROUGH-SWEEP: the heap's free bytes are the listed
    /// ones only (today's reading before the rule).
    pub(crate) static FORGOTTEN_UNCOUNTED_SABOTAGED: Cell<bool> = const { Cell::new(false) };
}

/// The forgotten term of [`old_free_heap_bytes`].
#[cfg(test)]
pub(crate) fn old_free_forgotten_bytes() -> usize {
    OLD_FREE_FORGOTTEN_BYTES.with(TriggerInput::get)
}

/// Hot-cache slot claimed by `OLD_FREE_FORGOTTEN_BYTES` (see
/// [`old_free_bytes_slot_index`]).
#[cfg(test)]
pub(crate) fn old_free_forgotten_bytes_slot_index() -> u32 {
    OLD_FREE_FORGOTTEN_BYTES.slot_index()
}

/// Hot-cache slot claimed by `OLD_FREE_BYTES`, which
/// `gc_budgeted_due_trigger` reads on every `gc_malloc`. Liveness
/// instrumentation for `gc::tests::trigger_path_tls`.
#[cfg(test)]
pub(crate) fn old_free_bytes_slot_index() -> u32 {
    OLD_FREE_BYTES.slot_index()
}

/// List one hole. Returns whether it was listed: a hole too small to carry
/// its link is not.
fn old_free_push(user_ptr: usize, total_size: usize, collecting_holder: bool) -> bool {
    crate::gc::heap_generation::debug_assert_heap_change_open();
    if user_ptr == 0
        || total_size < OLD_FREE_MIN_HOLE
        || crate::arena::old_sweep_quarantine_enabled()
    {
        return false;
    }
    old_free_list(user_ptr, total_size, collecting_holder);
    true
}

/// List a hole of at least [`OLD_FREE_MIN_HOLE`] bytes inside a mapped old
/// block.
fn old_free_list(user_ptr: usize, total_size: usize, collecting_holder: bool) {
    OLD_FREE_MAP.with(|m| {
        // SAFETY: the caller hands a hole inside a mapped old block, at
        // least OLD_FREE_MIN_HOLE bytes long.
        unsafe { m.borrow_mut().push(user_ptr, total_size, collecting_holder) };
    });
    OLD_FREE_BYTES.with(|c| c.set(c.get().saturating_add(total_size)));
    OLD_FREE_NONEMPTY.with(|c| c.set(true));
}

/// Rebuild the hole list from the heap itself: every invalidated dead
/// header (`obj_type == 0` — only `invalidate_dead_old_arena_header`
/// produces those; no live object has type 0) inside an old block that
/// still holds a live object. Called at the completion point of every
/// old-reclaiming sweep, replacing whatever the list held.
///
/// Rebuilding beats accumulating a staging vector during the sweep walk on
/// two counts, both measured on `12_large_live_set` (~700k dead old
/// objects): the staging vector alone added ~17 MB of peak RSS to the very
/// number this feature exists to lower, and rebuild is idempotent — a hole
/// consumed by reuse gets a real `obj_type` and drops out, a hole whose
/// block died is never visited, so no cross-sweep dedup bookkeeping can
/// drift. The walk is block-filtered (live old blocks only), so its cost
/// is O(objects in surviving old blocks), paid only on reclaim sweeps.
/// Threading the list through the holes makes it allocation-free as well:
/// the walk already has each hole's header in cache, and listing it is one
/// store to the word beside it.
pub(super) fn old_free_rebuild_from_live_old_blocks(
    block_has_live: &[bool],
    old_block_start: usize,
) {
    old_free_rebuild_from_old_blocks(old_block_start, |block_idx| {
        block_idx >= old_block_start && block_has_live.get(block_idx).copied().unwrap_or(false)
    });
}

/// [`old_free_rebuild_from_live_old_blocks`] over the old blocks `parse`
/// selects (global block indices, old block `i` as `old_block_start + i`).
pub(super) fn old_free_rebuild_from_old_blocks(
    old_block_start: usize,
    parse: impl FnMut(usize) -> bool,
) {
    old_free_clear();
    // The raw-headers walker is load-bearing: the walkable-gated walkers
    // (`arena_walk_objects_filtered` and friends) step over invalidated
    // headers WITHOUT invoking the callback, so a rebuild written against
    // them silently records zero holes. It also maintains each old block's
    // `old_free_holes` bit from the callback's answer, which is what lets
    // the block reset sites skip the chain walk for a block with no hole.
    crate::arena::old_arena_walk_all_headers_listing_holes(
        old_block_start,
        parse,
        |header_ptr, _block_idx, collecting_holder| {
            let header = header_ptr as *mut GcHeader;
            unsafe {
                if (*header).obj_type == 0 {
                    let total_size = (*header).size as usize;
                    return old_free_push(
                        header as usize + GC_HEADER_SIZE,
                        total_size,
                        collecting_holder,
                    );
                }
            }
            false
        },
    );
}

/// Stop handing out holes until the sweep that starts now lists them again
/// (#11842).
///
/// A budgeted sweep walks the heap across mutator windows, and an object born
/// in one of them carries no mark: allocate-black ends where the sweep begins.
/// A listed hole in a block the walk has not reached yet would place such an
/// object where the walk is still to look, and the walk would free it while
/// the program holds it. The sweep's own rebuild ([`old_free_rebuild_from_old_blocks`])
/// lists every hole again once the walk is done, so this costs only the reuse
/// during the walk. A sweep that never finishes leaves the list empty until the
/// next one does; the bytes stay in the heap either way.
///
/// R-READING-THROUGH-SWEEP (TRIGFULL1): the listed bytes move to the forgotten
/// count instead of vanishing, so the heap's free bytes stay counted while the
/// walk runs. The count stays exact until the rebuild: nothing can take a
/// forgotten hole (the list is empty) and no old block is reset or released
/// before it (dead blocks go in the cleanup after the rebuild;
/// `old_free_filter_range` asserts it).
pub(super) fn old_free_forget_until_rebuild() {
    let forgotten = old_free_heap_bytes();
    old_free_clear();
    OLD_FREE_FORGOTTEN_BYTES.with(|c| c.set(forgotten));
}

/// Drop every listed hole. The holes stay invalidated in the heap, so the
/// next rebuild finds them again.
fn old_free_clear() {
    // The extent's rest is a dead header in the heap: the next rebuild lists
    // it once, so the extent must not list it again.
    PROMOTION_EXTENT.with(|c| c.set((0, 0)));
    OLD_FREE_MAP.with(|m| m.borrow_mut().clear());
    OLD_FREE_BYTES.with(|c| c.set(0));
    // Every hole is listed again by the rebuild that called this, or moved
    // to the forgotten count by the forget that called it.
    OLD_FREE_FORGOTTEN_BYTES.with(|c| c.set(0));
    OLD_FREE_NONEMPTY.with(|c| c.set(false));
}

/// Take `total_size` bytes from the smallest listed hole that holds them,
/// splitting off the rest, if one exists. When
/// `excluded_pages` is non-empty the caller is mid-defrag and must not
/// allocate on the pages it is evacuating; holes on those pages are
/// skipped (and retained).
pub(crate) fn old_free_take(
    total_size: usize,
    excluded_pages: Option<&crate::fast_hash::PtrHashSet<usize>>,
) -> Option<usize> {
    let user = old_free_take_class(total_size, excluded_pages, false);
    if let Some(user) = user {
        crate::snap_census::birth_user(user, total_size);
    }
    user
}

pub(crate) fn old_free_take_collecting_holder(total_size: usize) -> Option<usize> {
    let user = old_free_take_class(total_size, None, true);
    if let Some(user) = user {
        crate::snap_census::birth_user(user, total_size);
    }
    user
}

fn old_free_take_class(
    total_size: usize,
    excluded_pages: Option<&crate::fast_hash::PtrHashSet<usize>>,
    collecting_holder: bool,
) -> Option<usize> {
    if !OLD_FREE_NONEMPTY.with(Cell::get) {
        return None;
    }
    let (hole, hole_size) = OLD_FREE_MAP.with(|m| {
        // SAFETY: every listed hole is in a mapped old block.
        unsafe {
            m.borrow_mut()
                .take_fit(
                    total_size,
                    collecting_holder,
                    |header, size| match excluded_pages {
                        None => true,
                        // Mid-defrag: never a hole that touches a page being
                        // evacuated (its remainder stays listed for this pass).
                        Some(excluded) => {
                            let first = crate::arena::generation_page_for_addr(header);
                            let last = crate::arena::generation_page_for_addr(header + size - 1);
                            !(first..=last).any(|page| excluded.contains(&page))
                        }
                    },
                )
        }
    })?;
    OLD_FREE_BYTES.with(|c| c.set(c.get().saturating_sub(hole_size)));
    if hole_size > total_size {
        // Split: the object takes the hole's head, the rest stays a hole
        // (`take_fit` only splits when the rest can carry its link).
        let rest = hole - GC_HEADER_SIZE + total_size;
        // SAFETY: the rest of a hole just unlinked.
        unsafe { write_hole_header(rest, hole_size - total_size) };
        old_free_list(
            rest + GC_HEADER_SIZE,
            hole_size - total_size,
            collecting_holder,
        );
    }
    old_free_sync_nonempty();
    Some(hole)
}

/// Unlink every listed hole whose header `unlink(header, total_size)` selects,
/// returning the bytes removed.
fn old_free_unlink_where(mut unlink: impl FnMut(usize, usize) -> bool) -> usize {
    let mut removed_bytes = 0usize;
    OLD_FREE_MAP.with(|m| {
        m.borrow_mut().for_each_chain(|total_size, head| {
            // SAFETY: every hole on the chain is listed.
            let removed =
                unsafe { old_free_retain_chain(head, |header| !unlink(header, total_size)) };
            removed_bytes = removed_bytes.saturating_add(removed.saturating_mul(total_size));
        });
    });
    OLD_FREE_BYTES.with(|c| c.set(c.get().saturating_sub(removed_bytes)));
    old_free_sync_nonempty();
    removed_bytes
}

/// Unlink every hole inside `[base, base + size)`. Called by the old-block
/// reset/dealloc paths before they recycle a block's bytes — a stale
/// entry would otherwise hand out a pointer into memory the bump
/// allocator is about to overwrite (or that has been returned to the OS),
/// and every chain threaded through it would follow a link that is no
/// longer there. The sites call it only for a block whose
/// `old_free_holes` bit is set; see the module docs.
pub(crate) fn old_free_filter_range(base: usize, size: usize) {
    if size == 0 {
        return;
    }
    // R-READING-THROUGH-SWEEP: the forgotten count holds no per-block part,
    // so no block may be recycled between a sweep's forget and its rebuild.
    debug_assert_eq!(
        OLD_FREE_FORGOTTEN_BYTES.with(TriggerInput::get),
        0,
        "an old block is recycled while a sweep has its holes forgotten"
    );
    let end = base.saturating_add(size);
    let mut inside = |header: usize, _: usize| header >= base && header < end;
    promotion_extent_drop_where(&mut inside);
    if !OLD_FREE_NONEMPTY.with(Cell::get) {
        return;
    }
    old_free_unlink_where(inside);
}

/// Drop every hole that lies on one of `excluded_pages`, returning the bytes
/// removed.
///
/// An evacuation pass may not reuse a hole on a page it is evacuating, and
/// `old_free_take` enforces that per allocation by scanning the size
/// chain for the first entry that is not excluded. When the excluded pages
/// are exactly the fragmented ones — which is the whole point of a defrag
/// pass — essentially every hole in the list is excluded, so that scan walks
/// the entire chain, fails, and falls through to the bump allocator, once
/// per moved object. Measured on the #9644 fixture before this existed:
/// 235,241 objects evacuated in 139 SECONDS, all of it inside the evacuation
/// phase (`phase_us.evacuation = 139381527`).
///
/// The holes on those pages are unusable for the duration of the pass and the
/// block is released at the end of it, so drop them once here — an O(free
/// list) pass instead of O(moved objects x free list).
pub(crate) fn old_free_filter_pages(excluded_pages: &crate::fast_hash::PtrHashSet<usize>) -> usize {
    if excluded_pages.is_empty() {
        return 0;
    }
    let mut excluded = |header: usize, total_size: usize| {
        let first = crate::arena::generation_page_for_addr(header);
        let last = crate::arena::generation_page_for_addr(header + total_size - 1);
        (first..=last).any(|page| excluded_pages.contains(&page))
    };
    promotion_extent_drop_where(&mut excluded);
    if !OLD_FREE_NONEMPTY.with(Cell::get) {
        return 0;
    }
    old_free_unlink_where(excluded)
}

#[cfg(test)]
pub(super) fn old_free_push_for_test(user_ptr: usize, total_size: usize) {
    let _heap_change = crate::gc::heap_generation::HeapChange::begin(
        crate::gc::heap_generation::HeapChangeKind::Sweep,
    );
    if old_free_push(user_ptr, total_size, false) {
        // A hole listed outside a rebuild must still be unlinked when its
        // block is recycled.
        crate::arena::old_arena_note_listed_hole_for_test(user_ptr - GC_HEADER_SIZE);
    }
}

#[cfg(test)]
pub(super) fn old_free_reset_for_test() {
    old_free_clear();
}

/// The open promotion extent `[cursor, end)`.
#[cfg(test)]
pub(super) fn promotion_extent_for_test() -> (usize, usize) {
    PROMOTION_EXTENT.with(Cell::get)
}

/// Every listed hole's user pointer, chain by chain (each chain head first),
/// with its size.
#[cfg(test)]
pub(super) fn old_free_listed_for_test() -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    OLD_FREE_MAP.with(|m| {
        m.borrow_mut().for_each_chain(|total_size, head| {
            let mut hole = *head;
            while hole != 0 {
                out.push((hole, total_size));
                // SAFETY: `hole` is listed.
                hole = unsafe { old_free_link(hole) };
            }
        });
    });
    out
}

#[cfg(test)]
pub(super) fn old_free_entry_count() -> usize {
    old_free_listed_for_test().len()
}
