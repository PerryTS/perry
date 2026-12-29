//! `PERRY_ALLOC_SITE_SAMPLE=<bytes>`: byte-proportional allocation-site
//! sampling for the GC arena — WHAT allocates, by call chain and object type.
//!
//! The question it answers: a 3,300-character streamed reply in the compiled
//! claude-code TUI pushes ~890 MB through the nursery (86 copying minors)
//! while node allocates a small fraction of that for the same interaction.
//! Nothing in the runtime could say which JS operation, or which runtime
//! helper under it, produced the volume. This does, the way V8's sampling
//! heap profiler does: every `<bytes>` of arena allocation, capture the
//! native return-address chain of the allocation that crossed the boundary.
//! Each sample stands for `<bytes>` of allocation, so a site's share of the
//! samples is its share of the bytes, independent of its object size mix.
//!
//! Coverage:
//!
//! * every runtime allocation path — [`super::arena_alloc_gc`],
//!   `arena_alloc_gc_no_collect`, the old-gen births, the longlived arena —
//!   decrements a per-thread countdown (one relaxed atomic load when the
//!   sampler is off, the only cost the default build pays);
//! * compiled births bump a run of a page without a call, so while sampling is
//!   on every run is ONE cell ([`every_birth_enters`]): each birth takes the
//!   slow or the refill entry, which charges it to the same countdown
//!   ([`inline_birth`], [`inline_run`]). A birth that crosses the point is the
//!   sample. When the sampler is off a run is the whole free run.
//! * the cap composes with R-ASSIST-QUANTUM's (`inline::allocation_limit`
//!   takes the min of both): while the sampler caps, the quantum's point is
//!   kept across the sampler's refreshes ([`quantum_point`]) and a trip is
//!   the quantum's only past that point ([`quantum_trip_limit`]).
//!
//! Report: `[alloc-site] …` lines after each copying minor and at process
//! exit — totals, bytes by object type, and the top sites as an
//! innermost-first chain resolved to JS display names where a frame is
//! compiled user code (`crate::error::describe_chain`), else the linker
//! symbol. Cumulative since process start.

// Without the `gc-instruments` feature this instrument's entry predicate is a
// constant "off" (inlined, so every caller's guarded branch folds away and the
// instrument links nothing); the rest of the module stays compiled so it
// cannot rot, hence the allow.
#![cfg_attr(not(perry_gc_instruments), allow(dead_code, unused_imports))]

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};

/// Sampling interval in bytes; 0 = off. Written once at `gc_init`.
static INTERVAL: AtomicUsize = AtomicUsize::new(0);

/// The interval a bare `=1`/`on` selects; pinned by the knob test.
pub(crate) const DEFAULT_INTERVAL_BYTES: usize = 64 * 1024;
const DEPTH: usize = 6;
const TYPE_SLOTS: usize = 32;

#[derive(Default, Clone)]
struct Site {
    samples: u64,
    sampled_bytes: u64,
    by_type: [u32; TYPE_SLOTS],
}

#[derive(Default)]
struct Table {
    sites: HashMap<[usize; DEPTH], Site>,
    samples: u64,
    sampled_bytes: u64,
    by_type: [u64; TYPE_SLOTS],
    inline_trips: u64,
}

crate::perry_thread_local! {
    static UNTIL: Cell<usize> = const { Cell::new(0) };
    static TABLE: RefCell<Table> = RefCell::new(Table::default());
    /// While the sampler caps the inline limit: the R-ASSIST-QUANTUM point
    /// last composed, `(block data, offset)` (`(0, 0)`: none).
    static QUANTUM_POINT: Cell<(usize, usize)> = const { Cell::new((0, 0)) };
}

#[cfg(test)]
crate::perry_thread_local! {
    /// This thread's interval, overriding the process one (0: not set).
    static TEST_INTERVAL: Cell<usize> = const { Cell::new(0) };
    /// Negative controls: 1 = no limit lowering, 2 = the slow entry does not
    /// charge the birth that crossed the cap.
    static TEST_SABOTAGE: Cell<u8> = const { Cell::new(0) };
}

/// Read `PERRY_ALLOC_SITE_SAMPLE` once (from `gc_init`). A bare `1` or an
/// unparsable value selects the default interval.
/// The sampling interval, or 0 when off. A constant 0 without the
/// `gc-instruments` feature, so the allocation fast paths drop the check.
#[cfg(perry_gc_instruments)]
#[inline(always)]
fn current_interval() -> usize {
    #[cfg(test)]
    {
        let t = TEST_INTERVAL.with(Cell::get);
        if t != 0 {
            return t;
        }
    }
    INTERVAL.load(Ordering::Relaxed)
}

/// The sampler caps the inline limit (on, and not LIFE I2 A).
#[inline(always)]
fn caps() -> bool {
    if current_interval() == 0 {
        return false;
    }
    #[cfg(perry_gc_instruments)]
    if super::alloc_life::on() {
        return false;
    }
    #[cfg(test)]
    if TEST_SABOTAGE.with(Cell::get) == 1 {
        return false;
    }
    true
}

#[cfg(not(perry_gc_instruments))]
#[inline(always)]
fn current_interval() -> usize {
    0
}

#[cfg(not(perry_gc_instruments))]
pub(crate) fn init_from_env() {}

#[cfg(perry_gc_instruments)]
pub(crate) fn init_from_env() {
    // LIFE I2 A: the lifetime measurement's exact allocation census takes the
    // countdown (and every allocation path this sampler takes) for itself.
    let life = super::alloc_life::init_from_env();
    if life != 0 {
        INTERVAL.store(life, Ordering::Relaxed);
        return;
    }
    let raw = std::env::var("PERRY_ALLOC_SITE_SAMPLE").ok();
    let interval = parse_interval(raw.as_deref());
    if interval == 0 {
        return;
    }
    INTERVAL.store(interval, Ordering::Relaxed);
    eprintln!("[alloc-site] sampling every {interval} bytes of arena allocation");
}

/// The knob's value semantics, as a pure function so the OFF state can be
/// pinned by `gc/tests/env_knob_parse.rs` without touching the process
/// environment (the shared GC-knob vocabulary, #7991): the boolean spellings
/// read through [`crate::gc::env_flag_from_value`] — `1`/`on`/`true`/`yes`
/// select [`DEFAULT_INTERVAL_BYTES`], every OFF spelling and every typo read
/// as OFF; an integer ≥ 2 is the interval in bytes, floored at
/// [`MIN_INTERVAL_BYTES`] so a stray small value cannot turn every allocation
/// into a stack walk.
pub(crate) fn parse_interval(raw: Option<&str>) -> usize {
    if crate::gc::env_flag_from_value(raw) {
        return DEFAULT_INTERVAL_BYTES;
    }
    raw.and_then(|r| r.trim().parse::<usize>().ok())
        .filter(|&v| v >= 2)
        .map_or(0, |v| v.max(MIN_INTERVAL_BYTES))
}

/// Smallest interval an explicit integer can select.
pub(crate) const MIN_INTERVAL_BYTES: usize = 256;

/// Runtime bumps may defer pacing accounting, but sampling must charge their
/// bytes here, once, with the runtime type rather than the generated type.
#[inline(always)]
pub(crate) fn runtime_bump_permitted() -> bool {
    current_interval() == 0
}

/// A runtime-path allocation of `total` bytes (header included) of
/// `obj_type` is about to happen.
#[inline(always)]
pub(crate) fn note(total: usize, obj_type: u8) {
    let interval = current_interval();
    if interval == 0 {
        return;
    }
    note_slow(total, obj_type, interval);
}

/// Charge `bytes` to the countdown; true when a sample is due (the countdown
/// is then re-armed with a full interval).
#[inline]
fn countdown(bytes: usize, interval: usize) -> bool {
    UNTIL.with(|u| {
        let left = u.get();
        if left > bytes {
            u.set(left - bytes);
            false
        } else {
            u.set(interval);
            true
        }
    })
}

#[cold]
#[optimize(size)]
#[inline(never)]
fn note_slow(total: usize, obj_type: u8, interval: usize) {
    #[cfg(perry_gc_instruments)]
    if super::alloc_life::on() {
        super::alloc_life::runtime(total, obj_type);
        return;
    }
    if countdown(total, interval) {
        sample(total, obj_type, false);
    }
}

/// A site is writing the inline bump offset back to its arena block:
/// `inline_offset - block_offset` bytes were allocated by the compiled fast
/// path since the last sync. Charge them to the shared countdown.
#[inline(always)]
pub(crate) fn note_inline_sync(block_offset: usize, inline_offset: usize) {
    let interval = current_interval();
    #[cfg(perry_gc_instruments)]
    if interval != 0 && super::alloc_life::on() {
        super::alloc_life::flush_slow();
    }
    if interval == 0 || inline_offset <= block_offset {
        return;
    }
    note_inline_slow(block_offset, inline_offset, interval);
}

#[cold]
#[optimize(size)]
#[inline(never)]
fn note_inline_slow(block_offset: usize, inline_offset: usize, interval: usize) {
    let bytes = inline_offset - block_offset;
    #[cfg(perry_gc_instruments)]
    if super::alloc_life::on() {
        // Every write-back site syncs the current Eden block, whose data
        // pointer the inline state mirrors.
        let data = unsafe { (*super::hot_inline_state()).data };
        super::alloc_life::inline_burst(data, block_offset, inline_offset);
        return;
    }
    if countdown(bytes, interval) {
        // The inline allocator only births class instances (`GC_TYPE_OBJECT`
        // with a per-site header image); the size charged is the whole burst.
        sample(bytes, crate::gc::GC_TYPE_OBJECT, true);
    }
}

/// While sampling, cap the mirrored inline block limit at the bytes left
/// before the next sample, so the compiled fast path returns to the runtime
/// (`js_inline_arena_slow_alloc`, whose write-back charges the burst) exactly
/// when a sample is due. Identity when off.
#[inline(always)]
pub(crate) fn inline_limit(offset: usize, block_size: usize) -> usize {
    // LIFE I2 A draws per object at the walk, in any order: no cap needed.
    if !caps() {
        return block_size;
    }
    let left = UNTIL.with(Cell::get).max(1);
    block_size.min(offset.saturating_add(left))
}

/// R-ASSIST-QUANTUM's point for the inline limit of block `data` at
/// `offset`: `offset + q`. While the sampler caps, a refresh that is not the
/// quantum's own trip (the sampler's) keeps the point composed before, so
/// sample trips never push the quantum ahead.
#[inline(always)]
pub(crate) fn quantum_point(data: usize, offset: usize, q: usize) -> usize {
    let fresh = offset.saturating_add(q);
    if !caps() {
        return fresh;
    }
    QUANTUM_POINT.with(|c| match c.get() {
        (d, p) if d == data && p > offset => p,
        _ => {
            c.set((data, fresh));
            fresh
        }
    })
}

/// No quantum in force: no point is kept.
#[inline(always)]
pub(crate) fn no_quantum() {
    if caps() {
        QUANTUM_POINT.with(|c| c.set((0, 0)));
    }
}

/// The limit a slow entry's trip is judged against for R-ASSIST-QUANTUM
/// (`allocators::quantum_tripped`): the inline limit, or while the sampler
/// caps the quantum's own point (none: `usize::MAX`, never a trip).
#[inline(always)]
pub(crate) fn quantum_trip_limit(data: usize, limit: usize) -> usize {
    if !caps() {
        return limit;
    }
    QUANTUM_POINT.with(|c| match c.get() {
        (d, p) if d == data && p != 0 => p,
        _ => usize::MAX,
    })
}

/// The quantum tripped: the refresh after its assist starts a new point.
#[inline(always)]
pub(crate) fn quantum_trip_taken() {
    no_quantum();
}

fn sample(total: usize, obj_type: u8, inline_trip: bool) {
    let mut pcs = [0usize; crate::error::MAX_CAPTURED_FRAMES];
    let n = crate::error::capture_ips(&mut pcs);
    // Frame 0 is the return into this sampler; frame 1 is the allocation
    // helper (or, on the inline path, the write-back site), and the chain
    // walks out to the compiled JS function that owns the allocation.
    let mut key = [0usize; DEPTH];
    for (slot, pc) in key.iter_mut().zip(&pcs[1.min(n)..n]) {
        *slot = *pc;
    }
    let t = (obj_type as usize).min(TYPE_SLOTS - 1);
    TABLE.with(|table| {
        let Ok(mut table) = table.try_borrow_mut() else {
            return;
        };
        table.samples += 1;
        table.sampled_bytes += total as u64;
        table.by_type[t] += 1;
        if inline_trip {
            table.inline_trips += 1;
        }
        let site = table.sites.entry(key).or_default();
        site.samples += 1;
        site.sampled_bytes += total as u64;
        site.by_type[t] += 1;
    });
}

fn type_name(t: usize) -> &'static str {
    crate::gc::gc_type_info(t as u8).map_or("?", |i| i.name)
}

/// A fresh young header was written (LIFE I2 A: a pending sample learns its
/// address).
#[cfg(perry_gc_instruments)]
#[inline(always)]
pub(crate) fn placed(header: *mut u8, total: usize, obj_type: u8) {
    if super::alloc_life::on() {
        super::alloc_life::placed(header as usize, total, obj_type);
    }
}

/// LIFE I2 A: the compiled inline path's slow call handed out `size` bytes
/// at `raw` (its caller writes the header); charged to the countdown here.
/// The sampler: the birth itself is charged here (the burst before it was
/// charged at the write-back); when it crosses the sample point it is the
/// sample, and the resync after it sets the next point.
#[cfg(perry_gc_instruments)]
pub(crate) fn inline_slow_alloc(raw: *mut u8, size: usize) {
    if super::alloc_life::on() {
        super::alloc_life::slow_alloc(raw as usize, size);
        return;
    }
    let interval = current_interval();
    #[cfg(test)]
    if TEST_SABOTAGE.with(Cell::get) == 2 {
        return;
    }
    if interval != 0 && countdown(size, interval) {
        sample(size, crate::gc::GC_TYPE_OBJECT, true);
    }
}

/// While sampling (or LIFE I2 A) every run of a page is one cell, so no birth
/// of compiled code bypasses the runtime: each one is charged by the entry
/// that hands its cell out ([`inline_birth`], [`inline_run`]). A constant
/// false without the instrument.
#[inline(always)]
pub(crate) fn every_birth_enters() -> bool {
    #[cfg(test)]
    if TEST_SABOTAGE.with(Cell::get) == 1 {
        return false;
    }
    current_interval() != 0
}

/// The slow entry of compiled births handed out `size` bytes at `raw`.
#[inline(always)]
pub(crate) fn inline_birth(raw: *mut u8, size: usize) {
    #[cfg(perry_gc_instruments)]
    if current_interval() != 0 {
        inline_slow_alloc(raw, size);
    }
    let _ = (raw, size);
}

/// The refill entry of compiled births opened a run (one cell, see
/// [`every_birth_enters`]); the emitted arm takes it without another call.
#[inline(always)]
pub(crate) fn inline_run(state: &crate::pheap::ClassState) {
    if every_birth_enters() && state.offset < state.limit {
        let raw = state.data.wrapping_add(state.offset);
        inline_birth(raw, state.limit - state.offset);
    }
}

/// Tests: this thread's interval (0: the process one) and negative control.
#[cfg(test)]
pub(crate) fn set_test_interval(interval: usize, sabotage: u8) {
    TEST_INTERVAL.with(|c| c.set(interval));
    TEST_SABOTAGE.with(|c| c.set(sabotage));
    UNTIL.with(|c| c.set(0));
    QUANTUM_POINT.with(|c| c.set((0, 0)));
    TABLE.with(|t| *t.borrow_mut() = Table::default());
}

/// Tests: this thread's (samples, inline trips, sampled bytes).
#[cfg(test)]
pub(crate) fn test_counts() -> (u64, u64, u64) {
    TABLE.with(|t| {
        let t = t.borrow();
        (t.samples, t.inline_trips, t.sampled_bytes)
    })
}

/// Print the cumulative histogram. `label` names the occasion.
pub(crate) fn report(label: &str) {
    #[cfg(perry_gc_instruments)]
    if super::alloc_life::on() {
        if label == "exit" {
            super::alloc_life::write();
        } else {
            super::alloc_life::minor();
        }
        return;
    }
    let interval = current_interval();
    if interval == 0 {
        return;
    }
    TABLE.with(|table| {
        let Ok(table) = table.try_borrow() else {
            return;
        };
        if table.samples == 0 {
            return;
        }
        let est_total = table.samples * interval as u64;
        eprintln!(
            "[alloc-site] {label}: interval={interval} samples={} est_bytes={est_total} inline_trips={} sites={}",
            table.samples,
            table.inline_trips,
            table.sites.len()
        );
        let mut types: Vec<(usize, u64)> = table
            .by_type
            .iter()
            .enumerate()
            .filter(|&(_, &c)| c > 0)
            .map(|(t, &c)| (t, c))
            .collect();
        crate::cold_sort::sort_by_key(&mut types, |&(_, c)| std::cmp::Reverse(c));
        let mut line = String::from("[alloc-site]   by-type:");
        for (t, c) in types {
            line.push_str(&format!(
                " {}={}MB",
                type_name(t),
                c * interval as u64 / (1024 * 1024)
            ));
        }
        eprintln!("{line}");
        let mut sites: Vec<(&[usize; DEPTH], &Site)> = table.sites.iter().collect();
        crate::cold_sort::sort_by_key(&mut sites, |(_, s)| std::cmp::Reverse(s.samples));
        for (key, s) in sites.iter().take(30) {
            let n = key.iter().position(|&p| p == 0).unwrap_or(DEPTH);
            let mut top_types: Vec<(usize, u32)> = s
                .by_type
                .iter()
                .enumerate()
                .filter(|&(_, &c)| c > 0)
                .map(|(t, &c)| (t, c))
                .collect();
            crate::cold_sort::sort_by_key(&mut top_types, |&(_, c)| std::cmp::Reverse(c));
            let types: Vec<String> = top_types
                .iter()
                .take(3)
                .map(|(t, c)| format!("{}:{}%", type_name(*t), *c as u64 * 100 / s.samples))
                .collect();
            eprintln!(
                "[alloc-site]   est_bytes={} samples={} mean_obj={} types={} site={}",
                s.samples * interval as u64,
                s.samples,
                s.sampled_bytes / s.samples,
                types.join(","),
                crate::error::describe_chain(&key[..n], 5)
            );
        }
    });
}
