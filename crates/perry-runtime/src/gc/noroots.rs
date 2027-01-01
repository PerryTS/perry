//! The conservative scan as a root source
//! (NOROOTS_DESIGN.md).
//!
//! `PHEAP_ROOTS=scan`: [`scan_roots`] runs in the root scan of
//! every collection and is the only stack root source; the stack maps are not
//! walked (`roots::visit_shadow_stack_root_slots`).
//!
//! `PHEAP_ROOTS=compare`. Order within one collection:
//! 1. the root scan runs its precise sources as before; build 14's own stack
//!    scan (allocation-point collections) is NOT run ([`scan_decision`]), so
//!    the first trace gives the precise live set;
//! 2. the trace runs to its end;
//! 3. [`after_trace`]: the scan (`pheap::scan`) names cells; every cell a
//!    stack-map root names must be among them, else `[noroots] MISSED` and
//!    abort; every named cell that is not marked is marked and seeded;
//! 4. the trace runs again; what it marked is counted (cells and bytes, young
//!    or old after this collection). Those cells stay marked.
//!
//! An old cell named in a young collection is left alone: it carries its mark,
//! it is live until the next full, and its young children are on the
//! remembered list. Nothing is pinned.

use super::*;
use crate::pheap::scan;

#[derive(Clone, Copy, Default)]
struct Marked {
    young_cells: u64,
    young_bytes: u64,
    old_cells: u64,
    old_bytes: u64,
}

/// Marked cells of the page heap now: those that stay young after this
/// collection (marked, never survived one) and the rest.
fn marked_now() -> Marked {
    let young = crate::pheap::young_collecting();
    let mut m = Marked::default();
    crate::pheap::for_each_cell(&mut |cell| {
        if !crate::pheap::test_mark(cell.header) {
            return;
        }
        if young && cell.generation == crate::pheap::Gen::New {
            m.young_cells += 1;
            m.young_bytes += cell.bytes as u64;
        } else {
            m.old_cells += 1;
            m.old_bytes += cell.bytes as u64;
        }
    });
    m
}

struct Pending {
    before: Marked,
    seeded: bool,
    young: bool,
    alloc_point: bool,
    words: u64,
    cand: u64,
    named: u64,
    precise_slots: u64,
    precise_cells: u64,
    by_form: [u64; 6],
    malloc_roots: u64,
    scan_ns: u64,
    maps_ns: u64,
}

crate::perry_thread_local! {
    static PENDING: std::cell::RefCell<Option<Pending>> = const { std::cell::RefCell::new(None) };
    static ALLOC_POINT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    // Audit builds: this collection's first stack scan was left to `after_trace`.
    #[cfg(feature = "pheap-audit")]
    static SCAN_DEFERRED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The root scan's decision about build 14's own stack scan. In compare mode
/// that scan is not run: the scan of this step runs after the precise trace.
/// In scan mode it is not run either: [`scan_roots`] replaces it.
pub(super) fn scan_decision(
    decision: ConservativeStackScanDecision,
) -> ConservativeStackScanDecision {
    if !scan::comparing() && !scan::scanning() {
        return decision;
    }
    ALLOC_POINT.with(|c| c.set(matches!(decision, ConservativeStackScanDecision::Scan)));
    ConservativeStackScanDecision::SkipDisabled
}

/// Does any loaded image carry root records (stack maps)? An
/// image without them was compiled without roots.
pub(crate) fn image_has_root_records() -> bool {
    roots::image_has_stack_map_sections()
}

// `malloc_named` tests a raw word for the alignment of a header once, for all its readings.
const _: () = assert!(GC_HEADER_SIZE % 8 == 0 && perry_abi::RECEIVER_HANDLE_FLOOR % 8 == 0);

/// Call `f` for every malloc object a word names, by rule NP-3 of the page heap: a tracked
/// start, boxed, raw, or raw without the receiver bias (compiled code may keep a receiver
/// only so); or, raw only, a tracked header address. A raw word may name two.
fn malloc_named(word: u64, f: &mut dyn FnMut(*mut GcHeader)) {
    let mut boxed = 0;
    if crate::value::is_heap_ref_bits(word) {
        let a = crate::value::heap_ref_addr(word);
        let header = a.saturating_sub(GC_HEADER_SIZE);
        if gc_malloc_headers_tracked([header])[0] {
            f(header as *mut GcHeader);
            boxed = a;
        }
        // With 32-bit pointers the same bits may be two raw words.
        if cfg!(target_pointer_width = "64") {
            return;
        }
    }
    let biased = scan::sabotage() & scan::NOBIAS == 0;
    for a in scan::raw_addresses(word) {
        // `gc_malloc` aligns a header to 8 bytes; header size and bias are multiples.
        if a % 8 != 0 || a == boxed {
            continue;
        }
        let start = a - GC_HEADER_SIZE;
        let receiver = match start.checked_add(perry_abi::RECEIVER_HANDLE_FLOOR) {
            Some(header) if biased => header,
            _ => 0,
        };
        let headers = [start, a, receiver];
        for (header, tracked) in headers.into_iter().zip(gc_malloc_headers_tracked(headers)) {
            if tracked {
                f(header as *mut GcHeader);
            }
        }
    }
}

/// The malloc objects of a word that names a cell of the page heap (`hit`) or not. A boxed
/// word names one thing. A raw one is two addresses, a bias apart, and each may lie in
/// another heap: the cell says nothing about the malloc object.
fn malloc_beside(word: u64, hit: bool, f: &mut dyn FnMut(*mut GcHeader)) {
    let one = cfg!(target_pointer_width = "64") && crate::value::is_heap_ref_bits(word);
    if !(hit && one) {
        malloc_named(word, f);
    }
}

/// `[header, header + size)` of every malloc object, by address (fulls only:
/// the counter of raw words that point inside one).
fn malloc_extents() -> Vec<(usize, usize)> {
    let mut extents: Vec<(usize, usize)> = MALLOC_STATE.with(|m| {
        m.borrow()
            .objects
            .iter()
            .map(|&h| (h as usize, h as usize + unsafe { (*h).size } as usize))
            .collect()
    });
    extents.sort_unstable();
    extents
}

enum Seed {
    Seeded,
    Marked,
    NoHeader,
}

/// The marking rule of a named cell: a usable header, not marked (reached
/// already, or old in a young collection) -> marked and seeded.
unsafe fn seed_cell(h: usize) -> Seed {
    let header = h as *mut GcHeader;
    unsafe {
        if *(h as *const u64) == 0
            || (*header).gc_flags & GC_FLAG_ARENA == 0
            || !gc_type_is_arena_walkable((*header).obj_type)
        {
            return Seed::NoHeader;
        }
        if mark_state::meet(header) & GC_FLAG_MARKED != 0
            || pin::pinned_counts_as_marked((*header).gc_flags)
        {
            return Seed::Marked;
        }
        mark_state::set_marked(header);
        mark::push_mark_seed(header);
    }
    Seed::Seeded
}

/// Mark and seed the malloc objects `word` names, which names a cell too (`hit`) or not.
/// True: it names something.
fn seed_malloc(word: u64, hit: bool, roots: &mut u64) -> bool {
    let mut any = hit;
    malloc_beside(word, hit, &mut |header| {
        any = true;
        unsafe {
            if mark_state::meet(header) & GC_FLAG_MARKED == 0
                && !pin::pinned_counts_as_marked((*header).gc_flags)
            {
                mark_state::set_marked(header);
                mark::push_mark_seed(header);
                *roots += 1;
            }
        }
    });
    any
}

/// What one scanned word keeps alive: every cell of this thread's page heap
/// it names (while that heap is being collected), and every malloc object it
/// names. `seeded` sees the outcome of each named cell. True: the word names
/// something. The one resolver of a word that may be a boxed value or a raw
/// address, wherever the word was read: the thread stack, a register, or a
/// buffer of handles on the Rust heap.
fn seed_word(
    word: u64,
    cells: bool,
    seeded: &mut dyn FnMut(Seed, scan::Form),
    malloc_roots: &mut u64,
) -> bool {
    let mut hit = false;
    if cells {
        scan::named(word, &mut |cell, form| {
            hit = true;
            let seed = || unsafe { seed_cell(cell.header as usize) };
            // Read with the receiver offset, any raw word may name a cell by chance.
            let seed = match form {
                scan::Form::Bias => crate::pheap::cmark::as_a_stack_word(seed),
                _ => seed(),
            };
            seeded(seed, form);
        });
    }
    seed_malloc(word, hit, malloc_roots)
}

/// A word of a handle buffer on the Rust heap. A handle is a value that would
/// be a stack word had its owner kept it in a local, so the buffer's word is
/// read as the stack scan reads a stack word: moving a handle from a local
/// into a buffer never changes what it keeps alive. True: the word names
/// something.
pub(super) fn mark_held_word(word: u64, valid_ptrs: &ValidPointerSet) -> bool {
    if !crate::pheap::young_collecting()
        && full_trace::handle_trace_active()
        && full_trace::observe_handle(word, valid_ptrs)
    {
        return true;
    }
    // An untagged word is an address only by its form: a lifetime check takes
    // no proof from it.
    #[cfg(perry_gc_instruments)]
    let _phase = (word & crate::value::TAG_MASK == 0)
        .then(|| pin::CopyingWalkPhaseGuard::enter(life_why::RAW_HELD_WORD));
    seed_word(word, crate::pheap::collecting(), &mut |_, _| {}, &mut 0)
}

/// The start address of everything a raw word of a handle buffer names, for a
/// visitor that reports values instead of marking them.
pub(super) fn held_word_starts(word: u64, f: &mut dyn FnMut(usize)) {
    let mut hit = false;
    scan::named(word, &mut |cell, _| {
        hit = true;
        f(cell.header as usize + GC_HEADER_SIZE);
    });
    malloc_beside(word, hit, &mut |header| f(header as usize + GC_HEADER_SIZE));
}

/// Unit tests: the words [`scan_roots`] looked up on this thread.
#[cfg(test)]
#[thread_local]
pub(super) static LOOKED_UP: std::cell::Cell<u64> = std::cell::Cell::new(0);

/// `PHEAP_ROOTS=scan`: the stack roots of this collection are the
/// cells and malloc objects the scan names. Called from the root scan
/// (ConservativeStack subphase) of every collection.
pub(super) fn scan_roots(valid_ptrs: &ValidPointerSet) {
    let cells = crate::pheap::collecting();
    // An audit build may leave the first stack scan of a collection to
    // `after_trace`; a later one (the final remark of a budgeted cycle) runs
    // here as always.
    #[cfg(feature = "pheap-audit")]
    if cells && scan::deferred() && !SCAN_DEFERRED.with(|c| c.replace(true)) {
        return;
    }
    let young = crate::pheap::young_collecting();
    let handles = full_trace::handle_trace_active();
    let started = std::time::Instant::now();
    let (mut words, mut cand, mut malloc_roots, mut no_header) = (0u64, 0u64, 0u64, 0u64);
    let mut by_form = [0u64; 6];
    let half = scan::half_mark();
    let every = scan::sabotage() & scan::ALLWORDS != 0;
    scan::for_each_word(&mut |word, at| {
        words += 1;
        if handles && full_trace::observe_handle(word, valid_ptrs) {
            return;
        }
        if !every && !scan::may_name(word) {
            return;
        }
        #[cfg(test)]
        LOOKED_UP.set(LOOKED_UP.get() + 1);
        let mut seeded = |seed: Seed, form: scan::Form| match seed {
            Seed::Seeded => {
                by_form[form as usize] += 1;
                if at < scan::REGS {
                    scan::REG_ONLY.set(scan::REG_ONLY.get() + 1);
                } else if at >= half {
                    scan::UPPER_ONLY.set(scan::UPPER_ONLY.get() + 1);
                }
            }
            Seed::NoHeader => no_header += 1,
            Seed::Marked => {}
        };
        if seed_word(word, cells, &mut seeded, &mut malloc_roots) {
            cand += 1;
        }
    });
    let scan_ns = started.elapsed().as_nanos() as u64;
    let alloc_point = ALLOC_POINT.with(|c| c.replace(false));
    // R-COMPILED-POINT (`gc::policy::owe_to_compiled_code`): a runtime function
    // on this stack may hold a cell no scanned word names.
    assert!(
        !alloc_point || !scan::compiled_points_only(),
        "a collection started inside an allocation on a target whose scan cannot read the runtime's frames"
    );
    let s = scan::stats();
    s.collections += 1;
    s.young += young as u64;
    s.alloc_point += alloc_point as u64;
    s.words_sum += words;
    s.words_max = s.words_max.max(words);
    s.cand_sum += cand;
    s.cand_max = s.cand_max.max(cand);
    for (sum, n) in s.extra_roots.iter_mut().zip(by_form) {
        *sum += n;
    }
    s.extra_malloc_roots += malloc_roots;
    s.no_header += no_header;
    s.scan_ns += scan_ns;
    s.scan_ns_max = s.scan_ns_max.max(scan_ns);
    if crate::pheap::SWITCHES && telemetry::gc_log_enabled() {
        let f = by_form;
        eprintln!(
            "[noroots] mode=scan kind={} point={} cells={} words={words} cand={cand} roots={} \
             by_form=boxed:{},start:{},header:{},interior:{},end:{},bias:{} malloc_roots={malloc_roots} no_header={no_header} scan_ns={scan_ns}",
            if young { "young" } else { "full" },
            if alloc_point { "alloc" } else { "precise" },
            cells,
            f.iter().sum::<u64>(),
            f[0],
            f[1],
            f[2],
            f[3],
            f[4],
            f[5]
        );
    }
}

#[cold]
#[inline(never)]
fn missed(cell: usize, value: u64, slot: usize, lo: usize, top: usize, words: u64) -> ! {
    let (pc, function) =
        pin::native_root_slot_context().map_or((0, 0), |c| (c.ip, c.function_address));
    eprintln!(
        "[noroots] MISSED cell=0x{cell:x} value=0x{value:016x} form={} slot=0x{slot:x} slot_in_scan_range={} \
         frame_pc=0x{pc:x} frame_fn=0x{function:x} kind={} scan=[0x{lo:x},0x{top:x}) words={words} sabotage={} (FATAL)",
        if value >> 48 == 0 { "raw" } else { "boxed" },
        slot >= lo && slot < top,
        if crate::pheap::young_collecting() {
            "young"
        } else {
            "full"
        },
        scan::sabotage()
    );
    std::process::abort();
}

/// The collection has ended: the next one may leave its first scan again.
#[cfg(feature = "pheap-audit")]
pub(super) fn collection_ended() {
    SCAN_DEFERRED.with(|c| c.set(false));
}

/// Called when a trace has run to its end in compare mode. False: cells were
/// seeded, the trace must run again. True: the comparison of this collection
/// is finished.
pub(super) fn after_trace(valid_ptrs: &ValidPointerSet) -> bool {
    if !crate::pheap::SWITCHES {
        return true;
    }
    if let Some(pending) = PENDING.with(|p| p.borrow_mut().take()) {
        finish(pending);
        return true;
    }
    if !crate::pheap::collecting() {
        return true;
    }
    #[cfg(feature = "pheap-audit")]
    crate::pheap::audit::before_stack();
    let young = crate::pheap::young_collecting();
    let before = marked_now();

    // The scan.
    let started = std::time::Instant::now();
    let handles = full_trace::handle_trace_active();
    let extents = if young { Vec::new() } else { malloc_extents() };
    let mut named: Vec<(usize, u8)> = Vec::new(); // (header, form)
    let (mut words, mut cand, mut malloc_roots, mut malloc_interior) = (0u64, 0u64, 0u64, 0u64);
    let (lo, top) = scan::for_each_word(&mut |word, _| {
        words += 1;
        if handles && full_trace::observe_handle(word, valid_ptrs) {
            return;
        }
        let had = named.len();
        scan::named(word, &mut |cell, form| {
            named.push((cell.header as usize, form as u8))
        });
        if seed_malloc(word, named.len() != had, &mut malloc_roots) {
            cand += 1;
            return;
        }
        if !extents.is_empty() && (0x1000..1u64 << 48).contains(&word) {
            let a = word as usize;
            let i = extents.partition_point(|e| e.0 <= a);
            if i > 0 && a < extents[i - 1].1 {
                malloc_interior += 1;
            }
        }
    });
    let scan_ns = started.elapsed().as_nanos() as u64;
    // By (header, form): the first entry of a cell carries its preferred form.
    named.sort_unstable();
    named.dedup_by_key(|e| e.0);

    // The precise side: every stack-map root's cell is among the named cells.
    let started = std::time::Instant::now();
    let (mut slots, mut cells, mut outside, mut no_cell) = (0u64, 0u64, 0u64, 0u64);
    roots::visit_shadow_stack_root_slots(|slot| {
        slots += 1;
        let at = slot.ptr as usize;
        if at < lo || at >= top {
            outside += 1;
        }
        let bits = unsafe { slot.read() };
        let Some(root) = slot.pointer_word(bits) else {
            return;
        };
        let addr = root.addr();
        let Some(cell) = crate::pheap::cell_of(addr) else {
            no_cell += crate::pheap::contains(addr) as u64;
            return;
        };
        cells += 1;
        let header = cell.header as usize;
        if named.binary_search_by_key(&header, |e| e.0).is_err() {
            missed(header, bits, at, lo, top, words);
        }
    });
    let maps_ns = started.elapsed().as_nanos() as u64;

    let s = scan::stats();
    s.precise_outside += outside;
    s.precise_no_cell += no_cell;
    s.malloc_interior += malloc_interior;
    let mut pending = Pending {
        before,
        seeded: malloc_roots != 0,
        young,
        alloc_point: ALLOC_POINT.with(|c| c.replace(false)),
        words,
        cand,
        named: named.len() as u64,
        precise_slots: slots,
        precise_cells: cells,
        by_form: [0u64; 6],
        malloc_roots,
        scan_ns,
        maps_ns,
    };
    // What only the scan names: marked and seeded for the second trace.
    for &(h, form) in &named {
        match unsafe { seed_cell(h) } {
            Seed::Seeded => pending.by_form[form as usize] += 1,
            Seed::NoHeader => s.no_header += 1,
            Seed::Marked => {}
        }
    }
    pending.seeded = pending.by_form.iter().sum::<u64>() + malloc_roots != 0;
    if pending.seeded {
        PENDING.with(|p| *p.borrow_mut() = Some(pending));
        return false;
    }
    finish(pending);
    true
}

fn finish(p: Pending) {
    let after = if p.seeded { marked_now() } else { p.before };
    let young_cells = after.young_cells.saturating_sub(p.before.young_cells);
    let young_bytes = after.young_bytes.saturating_sub(p.before.young_bytes);
    let old_cells = after.old_cells.saturating_sub(p.before.old_cells);
    let old_bytes = after.old_bytes.saturating_sub(p.before.old_bytes);
    let s = scan::stats();
    s.collections += 1;
    s.young += p.young as u64;
    s.alloc_point += p.alloc_point as u64;
    s.words_sum += p.words;
    s.words_max = s.words_max.max(p.words);
    s.cand_sum += p.cand;
    s.cand_max = s.cand_max.max(p.cand);
    s.named_sum += p.named;
    s.precise_slots += p.precise_slots;
    s.precise_cells += p.precise_cells;
    for (sum, n) in s.extra_roots.iter_mut().zip(p.by_form) {
        *sum += n;
    }
    s.extra_malloc_roots += p.malloc_roots;
    s.extra_young_cells += young_cells;
    s.extra_young_bytes += young_bytes;
    s.extra_old_cells += old_cells;
    s.extra_old_bytes += old_bytes;
    s.extra_young_bytes_max = s.extra_young_bytes_max.max(young_bytes);
    s.extra_old_bytes_max = s.extra_old_bytes_max.max(old_bytes);
    if !p.alloc_point {
        s.extra_bytes_precise_point += young_bytes + old_bytes;
    }
    s.scan_ns += p.scan_ns;
    s.scan_ns_max = s.scan_ns_max.max(p.scan_ns);
    s.maps_ns += p.maps_ns;
    s.maps_ns_max = s.maps_ns_max.max(p.maps_ns);
    if crate::pheap::SWITCHES && telemetry::gc_log_enabled() {
        let f = p.by_form;
        eprintln!(
            "[noroots] kind={} point={} words={} cand={} named={} precise_slots={} precise_cells={} extra_roots={} \
             by_form=boxed:{},start:{},header:{},interior:{},end:{},bias:{} extra_malloc_roots={} \
             extra_young_cells={young_cells} extra_young_bytes={young_bytes} extra_old_cells={old_cells} extra_old_bytes={old_bytes} \
             scan_ns={} maps_ns={}",
            if p.young { "young" } else { "full" },
            if p.alloc_point { "alloc" } else { "precise" },
            p.words,
            p.cand,
            p.named,
            p.precise_slots,
            p.precise_cells,
            f.iter().sum::<u64>(),
            f[0],
            f[1],
            f[2],
            f[3],
            f[4],
            f[5],
            p.malloc_roots,
            p.scan_ns,
            p.maps_ns
        );
    }
}
