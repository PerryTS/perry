//! Young-entry logs: per-side-table remembered sets for the copying minor
//! and the budgeted minor-only trace.
//!
//! # The problem this solves
//!
//! Every registered mutable-root scanner walks its whole table on every
//! collection. On the compiled claude-code TUI that is ~35k shape families,
//! ~120k descriptors and ~13k closure-prop owners per walk, three walks per
//! copying minor and two per budgeted minor (initial root scan + final
//! remark), 41+ minors per streamed reply — and every one of those walks found
//! `slots=0`: 34–56 ms per minor of scanner time discovering that nothing in
//! the table pointed at the nursery (`[gc-scanner-profile]`, 2026-09-04).
//!
//! Skipping a walk when the VISITOR is inert is unsound for the three expensive
//! tables: they ROOT (`visit_nanbox_u64_slot` on accessor get/set, `visit_nanbox_f64_slot`
//! on closure prop values, `visit_usize_slot` on carried keys arrays), and
//! rooting marks in Mark/Copy, so skipping drops live objects.
//!
//! # What a minor can act on
//!
//! A minor-scoped pass — the copying minor's preflight/mark/rewrite passes and
//! the budgeted cycle's `GcCollectionKind::Minor` root scan — neither moves
//! nor sweeps an OLD-generation object. `CopyingNurseryCollector::mark_addr`
//! returns an old address unchanged; `rewrite_raw_addr` follows forwarding
//! records that only a moved (young) object can carry; a minor-only trace's
//! marks on old headers are consumed by nothing (the minor sweep frees young
//! objects only, `PostTraceProbe::owner_is_dead` refuses old owners, and the
//! full path's remembered-set rebuild does not run for minors). So an entry
//! whose key AND every value are old is a provable no-op for every
//! minor-scoped visit. The set of addresses a minor CAN act on is the
//! complement: nursery, longlived (traced through, never swept, not barriered —
//! `barrier_parent_needs_remembering` is false for it) and malloc-GC objects
//! (swept by minors). [`addr_is_minor_relevant`] is that predicate.
//!
//! # The log
//!
//! [`YoungLog`] holds the KEYS of entries that may hold a minor-relevant
//! pointer. It is a log, not an index: duplicates and stale keys are allowed
//! (a stale key is a lookup miss and is dropped; a duplicate is visited twice,
//! idempotently). A minor-scoped scanner walks only the logged keys, visits
//! each entry exactly as the full walk would, and re-logs the entry iff it is
//! still relevant after the visit (a to-space survivor stays young; a promoted
//! object is old and drops out). A full-scope scanner walks the whole table as
//! before and REBUILDS the log from what it found.
//!
//! # The three rules (from `perry-young-gc-fixed-cost.md`)
//!
//! 1. **Arm before publish.** Every writer notes the key BEFORE the entry
//!    becomes findable. A note is one page-map probe (`classify_heap_generation`,
//!    hot-TLS cached) per pointer; an old key with old values notes nothing.
//! 2. **Machine-check the writer set.** Under `debug_assertions` a minor-scoped
//!    walk first re-derives the relevant set from the authoritative table and
//!    panics on any relevant entry the log does not name
//!    ([`debug_assert_logged`]). The `gc/tests` copying-minor fixtures run this
//!    on every collection, so deleting one `note` site is a red test, not a
//!    silent leak.
//! 3. **A skip needs a counter.** [`note_walk`] records, per walk, how many
//!    entries the log named, how many were visited, how many stayed relevant
//!    and how big the table was; `[gc-young-log]` prints them per collection
//!    under `PERRY_GC_DIAG=1`, and the tests read them back.
//!
//! Thread model: the shape and descriptor tables are agent-local
//! (`state()`), so their logs live beside them. The closure side tables are
//! process-global mutexed maps; their log is thread-local on purpose — an
//! entry's addresses belong to the heap of the thread that inserted it, and
//! only that thread's minors can act on them, so a foreign thread's walk must
//! neither visit nor drop them.

use std::cell::RefCell;

use super::GC_HEADER_SIZE;
use crate::arena::HeapSpace;

/// Keys of side-table entries that may hold a pointer a minor can act on.
pub(crate) struct YoungLog<K> {
    keys: Vec<K>,
    /// A recycled buffer, so the log does not grow from ZERO CAPACITY every
    /// collection. `take_sorted` hands `keys` out and installs this in its
    /// place, so the notes made while the caller walks the batch land in a Vec
    /// that already has room; `extend` and `take_spare` round the buffers
    /// back. Without it every cycle re-grew a 20k-entry Vec from empty — the
    /// same allocate-from-scratch shape these logs exist to remove from the
    /// scanners, reintroduced one level down.
    spare: Vec<K>,
}

impl<K: Copy + Ord> YoungLog<K> {
    pub(crate) const fn new() -> Self {
        Self {
            keys: Vec::new(),
            spare: Vec::new(),
        }
    }

    /// Record `key` as possibly minor-relevant. MUST run before the entry it
    /// describes becomes findable (rule 1). Adjacent duplicates — a hot
    /// `fn.x = …` loop — are collapsed; other duplicates are harmless.
    #[inline]
    pub(crate) fn note(&mut self, key: K) {
        if self.keys.last() != Some(&key) {
            self.keys.push(key);
        }
    }

    /// Take the logged keys, sorted and deduplicated, leaving the log empty.
    /// Notes made while the caller walks the batch (owner-move hooks fire
    /// from inside a visit) land in the emptied log and are picked up by the
    /// caller's next `take_sorted` round.
    pub(crate) fn take_sorted(&mut self) -> Vec<K> {
        // Swap the recycled buffer in rather than leaving a zero-capacity Vec
        // behind: the notes made while the caller walks the batch land here.
        let mut keys = std::mem::replace(&mut self.keys, std::mem::take(&mut self.spare));
        self.keys.clear();
        keys.sort_unstable();
        keys.dedup();
        keys
    }

    /// A buffer for a walk's `kept` list, reusing the log's spare capacity.
    /// Hand it back through [`extend`](Self::extend).
    pub(crate) fn take_spare(&mut self) -> Vec<K> {
        let mut buf = std::mem::take(&mut self.spare);
        buf.clear();
        buf
    }

    /// Keep the larger of the two drained buffers for the next cycle.
    fn stash_spare(&mut self, mut buf: Vec<K>) {
        buf.clear();
        if buf.capacity() > self.spare.capacity() {
            self.spare = buf;
        }
    }

    /// Re-log the keys a walk found still relevant.
    pub(crate) fn extend(&mut self, kept: Vec<K>) {
        if self.keys.is_empty() {
            let drained = std::mem::replace(&mut self.keys, kept);
            self.stash_spare(drained);
        } else {
            self.keys.extend_from_slice(&kept);
            self.stash_spare(kept);
        }
    }

    /// Drop every logged key, keeping both buffers' capacity. For a caller
    /// that has just PROVED its table empty: every key in the log is then
    /// stale, and a walk that early-returns on that proof would otherwise
    /// carry them forward for ever (the table resets `test_clear_*` use it
    /// for the same reason).
    pub(crate) fn clear(&mut self) {
        self.keys.clear();
        self.spare.clear();
    }

    /// Rule 2: the log must name every key in `relevant`. `relevant` is the
    /// set the caller re-derived from the authoritative table under
    /// `debug_assertions`; a miss is a writer that publishes without noting.
    #[cfg(any(debug_assertions, test))]
    pub(crate) fn debug_assert_logged(&self, table: &'static str, relevant: &[K])
    where
        K: std::fmt::Debug,
    {
        if relevant.is_empty() {
            return;
        }
        let mut logged = self.keys.clone();
        logged.sort_unstable();
        logged.dedup();
        for key in relevant {
            assert!(
                logged.binary_search(key).is_ok(),
                "young log for {table} does not name {key:?}, which holds a \
                 minor-relevant pointer: a writer of that table publishes \
                 without `note`-ing the key first (see gc/young_log.rs rule 1)"
            );
        }
    }
}

/// The space of the object at `addr`, as the next minor will find it.
///
/// A page-heap cell is old when it has its mark and its age bit, and a full
/// collection starts by clearing every mark: until the trace reaches an old
/// cell again, `classify_heap_space` calls it young. Its header still tells:
/// `TENURED` stays on an old cell, and a cell the full reaches gets it (it is
/// old when the full ends).
#[inline]
pub(crate) fn minor_space(addr: usize) -> HeapSpace {
    match crate::arena::classify_heap_space(addr) {
        HeapSpace::NurseryEden if crate::pheap::old_in_full(addr - GC_HEADER_SIZE) => {
            HeapSpace::Old
        }
        space => space,
    }
}

/// Can a minor-scoped pass act on the object at `addr`?
///
/// `false` is authoritative for ordinary old-generation space only: an old
/// object is neither moved nor swept by any minor, and it never becomes young
/// again. `PromotedYoung` remains relevant while an in-place promotion is in
/// flight because a speculative first-cycle attempt can still roll its retag
/// back and evacuate those objects. Dropping their keys during the attempt
/// would make the retry skip live side-table roots. Everything else a minor
/// moves, marks-through or sweeps answers `true` — nursery (eden + both
/// survivor halves), longlived, and malloc-GC objects. A non-heap word (handle
/// id, foreign-thread address, integer) answers `false` through the exact
/// malloc-registry probe, never a header sniff.
#[inline]
pub(crate) fn addr_is_minor_relevant(addr: usize) -> bool {
    if addr == 0 {
        return false;
    }
    match minor_space(addr) {
        HeapSpace::Old => false,
        HeapSpace::NurseryEden
        | HeapSpace::Survivor0
        | HeapSpace::Survivor1
        | HeapSpace::Longlived
        | HeapSpace::PromotedYoung => true,
        HeapSpace::Unknown | HeapSpace::Paged => {
            addr > GC_HEADER_SIZE
                && super::malloc::gc_malloc_header_is_tracked(
                    (addr - GC_HEADER_SIZE) as *const super::GcHeader,
                )
        }
    }
}

/// Can a minor move or reclaim the object at `addr`?
///
/// This is narrower than [`addr_is_minor_relevant`]: `Longlived` objects must
/// sometimes be traced *through*, but they are never themselves moved or
/// swept.  Side tables whose entries name known GC leaves (shape property
/// keys are strings/symbol headers) use this predicate so an immortal leaf
/// does not pin its entry in a young log forever.
#[inline]
pub(crate) fn addr_is_minor_collectible(addr: usize) -> bool {
    if addr == 0 {
        return false;
    }
    match minor_space(addr) {
        HeapSpace::NurseryEden
        | HeapSpace::Survivor0
        | HeapSpace::Survivor1
        | HeapSpace::PromotedYoung => true,
        HeapSpace::Old | HeapSpace::Longlived => false,
        HeapSpace::Unknown | HeapSpace::Paged => {
            addr > GC_HEADER_SIZE
                && super::malloc::gc_malloc_header_is_tracked(
                    (addr - GC_HEADER_SIZE) as *const super::GcHeader,
                )
        }
    }
}

/// [`addr_is_minor_collectible`] for a NaN-boxed value.
#[inline]
pub(crate) fn bits_are_minor_collectible(bits: u64) -> bool {
    if crate::value::is_heap_ref_bits(bits) {
        addr_is_minor_collectible(crate::value::heap_ref_addr(bits))
    } else {
        false
    }
}

/// One scanner walk's accounting (rule 3).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct YoungLogWalk {
    /// The walk was minor-scoped and visited only the logged keys.
    pub(crate) partial: bool,
    /// Full walk: entries considered (the whole table). Partial walk: keys
    /// drained from the log, deduped within each batch; re-keying can add batches.
    pub(crate) logged: u64,
    /// Entries actually visited (a full walk visits the whole table).
    pub(crate) visited: u64,
    /// Entries still relevant after the visit, i.e. the log size afterwards.
    pub(crate) kept: u64,
    /// Table size in the same units as a visit (distinct owners for closure
    /// side tables). A partial walk may revisit re-keyed entries, so `visited`
    /// can exceed this count.
    pub(crate) table_len: u64,
}

crate::perry_thread_local! {
    /// Per-table rows since the last `report_and_reset`, keyed by table name.
    static WALK_ROWS: RefCell<Vec<(&'static str, YoungLogWalk, u32)>> =
        const { RefCell::new(Vec::new()) };
    /// The most recent walk per table, for the tests (never reset).
    static LAST_WALK: RefCell<Vec<(&'static str, YoungLogWalk)>> =
        const { RefCell::new(Vec::new()) };
}

/// Record one walk. Cheap (one push per scanner per pass), so it is not
/// gated; printing is.
pub(crate) fn note_walk(table: &'static str, walk: YoungLogWalk) {
    LAST_WALK.with(|rows| {
        let mut rows = rows.borrow_mut();
        if let Some(row) = rows.iter_mut().find(|(name, _)| *name == table) {
            row.1 = walk;
        } else {
            rows.push((table, walk));
        }
    });
    if !super::diagnostic_hooks::enabled() {
        return;
    }
    WALK_ROWS.with(|rows| {
        let mut rows = rows.borrow_mut();
        if let Some(row) = rows.iter_mut().find(|(name, _, _)| *name == table) {
            row.1.partial &= walk.partial;
            row.1.logged += walk.logged;
            row.1.visited += walk.visited;
            row.1.kept += walk.kept;
            row.1.table_len = row.1.table_len.max(walk.table_len);
            row.2 += 1;
        } else {
            rows.push((table, walk, 1));
        }
    });
}

/// The most recent walk recorded for `table` on this thread.
#[cfg(test)]
pub(crate) fn last_walk(table: &'static str) -> Option<YoungLogWalk> {
    LAST_WALK.with(|rows| {
        rows.borrow()
            .iter()
            .find(|(name, _)| *name == table)
            .map(|(_, walk)| *walk)
    })
}

/// Print the rows accumulated since the last report and clear them. Called
/// beside `scanner_profile::report_and_reset` so the two read together.
pub(super) fn report_and_reset(cycle_label: &str) {
    if !super::diagnostic_hooks::enabled() {
        return;
    }
    let rows = WALK_ROWS.with(|rows| std::mem::take(&mut *rows.borrow_mut()));
    for (table, walk, passes) in rows {
        eprintln!(
            "[gc-young-log] {cycle_label} table={table} mode={} passes={passes} logged={} visited={} kept={} table_len={} skipped={}",
            if walk.partial { "young" } else { "full" },
            walk.logged,
            walk.visited,
            walk.kept,
            walk.table_len,
            (walk.table_len * u64::from(passes)).saturating_sub(walk.visited),
        );
    }
}
