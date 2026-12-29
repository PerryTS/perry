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
//! With `PHEAP_KEEPS=class|rev|form` step 3 seeds one GROUP of words at a
//! time (by where the word was, or by its form) and step 4 runs once per
//! group, so each group's reach is counted alone. A cell or a reach that two
//! groups share goes to the group seeded first: `class` and `rev` are the two
//! orders, and a group's true share lies between its two figures.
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

/// Words of one place (or one form) and the cells they name: `(header, form)`.
struct Group {
    class: u8,
    detail: usize,
    words: u64,
    cells: Vec<(usize, u8)>,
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
    /// `PHEAP_KEEPS` grouping: the groups not yet seeded (the next one last),
    /// the group whose trace is running, and the marked counts before it.
    grouped: bool,
    groups: Vec<Group>,
    current: Option<(u8, usize, u64)>,
    last: Marked,
}

crate::perry_thread_local! {
    static PENDING: std::cell::RefCell<Option<Pending>> = const { std::cell::RefCell::new(None) };
    static ALLOC_POINT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    // Diagnostic only (`PHEAP_KEEPS=who`): this collection's first stack scan was left to `after_trace`;
    // the return-address words of that scan (address, word), ascending; the executable ranges of the process.
    static WHO_DEFERRED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static RETS: std::cell::RefCell<Vec<(usize, usize)>> = const { std::cell::RefCell::new(Vec::new()) };
    static CODE: std::cell::RefCell<Option<Vec<(usize, usize)>>> = const { std::cell::RefCell::new(None) };
    // Diagnostic only (`PHEAP_KEEPS=class`): the root locations of a compiled function, decoded once.
    static FUNCTION_SLOTS: std::cell::RefCell<std::collections::BTreeMap<usize, Vec<(u16, i32)>>> = const { std::cell::RefCell::new(std::collections::BTreeMap::new()) };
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

/// `PHEAP_KEEPS=who`: is `word` a return address (it points into executable
/// memory, behind a call instruction)?
fn returns_into_code(word: u64) -> bool {
    let w = word as usize;
    CODE.with(|code| {
        let mut code = code.borrow_mut();
        let ranges = code.get_or_insert_with(|| {
            let mut ranges = Vec::new();
            if let Ok(maps) = std::fs::read_to_string("/proc/self/maps") {
                for line in maps.lines() {
                    let mut parts = line.split_whitespace();
                    let (Some(range), Some(perms)) = (parts.next(), parts.next()) else {
                        continue;
                    };
                    if !perms.starts_with("r-x") {
                        continue;
                    }
                    if let Some((lo, hi)) = range.split_once('-') {
                        if let (Ok(lo), Ok(hi)) =
                            (usize::from_str_radix(lo, 16), usize::from_str_radix(hi, 16))
                        {
                            ranges.push((lo, hi));
                        }
                    }
                }
            }
            ranges
        });
        if !ranges.iter().any(|r| w >= r.0 + 8 && w < r.1) {
            return false;
        }
        unsafe {
            let b = |k: usize| *((w - k) as *const u8);
            b(5) == 0xE8
                || [2usize, 3, 6, 7]
                    .iter()
                    .any(|&k| b(k) == 0xFF && (b(k - 1) >> 3) & 7 == 2)
        }
    })
}

/// The malloc object a word names: a tracked start (boxed or raw), or, raw
/// only, a tracked header address.
fn malloc_named(word: u64) -> Option<*mut GcHeader> {
    let at_start = |a: usize| {
        let header = a.wrapping_sub(GC_HEADER_SIZE) as *mut GcHeader;
        (a >= GC_HEADER_SIZE + 0x1000 && gc_malloc_header_is_tracked(header)).then_some(header)
    };
    if crate::value::is_heap_ref_bits(word) {
        let named = at_start(crate::value::heap_ref_addr(word));
        // With 32-bit pointers the same bits may be two raw words.
        if named.is_some() || cfg!(target_pointer_width = "64") {
            return named;
        }
    }
    scan::raw_addresses(word).find_map(|a| {
        at_start(a).or_else(|| {
            gc_malloc_header_is_tracked(a as *const GcHeader).then_some(a as *mut GcHeader)
        })
    })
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
        if mark_state::is_marked(header) || pin::pinned_counts_as_marked((*header).gc_flags) {
            return Seed::Marked;
        }
        mark_state::set_marked(header);
        mark::push_mark_seed(header);
    }
    Seed::Seeded
}

/// Mark and seed the malloc object `word` names, if any. True: it names one.
fn seed_malloc(word: u64, roots: &mut u64) -> bool {
    let Some(header) = malloc_named(word) else {
        return false;
    };
    unsafe {
        if !mark_state::is_marked(header) && !pin::pinned_counts_as_marked((*header).gc_flags) {
            mark_state::set_marked(header);
            mark::push_mark_seed(header);
            *roots += 1;
        }
    }
    true
}

/// A collection inside an allocation on a target whose scan does not see the
/// runtime's own locals (rule NP-6: the slack valves, `minor()`, an emergency
/// full; every other collection there starts at a precise point). A helper may
/// hold a cell it has just made and not yet stored or rooted, so every cell
/// allocated since the last collection is a root of this one. What of them is
/// garbage the next collection frees.
///
/// A full may follow another collection at once (an emergency: the system
/// refused memory), when little is new and a helper's cell has just become a
/// survivor. So a full keeps every young cell; it is there for the old ones.
/// A young one starts here only after the slack of its deferral.
fn seed_births(young: bool) {
    use crate::pheap::Gen;
    crate::pheap::for_each_cell(&mut |cell| {
        if cell.generation == Gen::New || (!young && cell.generation == Gen::Survivor) {
            unsafe { seed_cell(cell.header as usize) };
        }
    });
}

/// What one scanned word keeps alive: every cell of this thread's page heap
/// it names (while that heap is being collected), else the malloc object it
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
            seeded(unsafe { seed_cell(cell.header as usize) }, form);
        });
    }
    hit || seed_malloc(word, malloc_roots)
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
    if !hit {
        if let Some(header) = malloc_named(word) {
            f(header as usize + GC_HEADER_SIZE);
        }
    }
}

/// `PHEAP_ROOTS=scan`: the stack roots of this collection are the
/// cells and malloc objects the scan names. Called from the root scan
/// (ConservativeStack subphase) of every collection.
pub(super) fn scan_roots(valid_ptrs: &ValidPointerSet) {
    let cells = crate::pheap::collecting();
    // `PHEAP_KEEPS=who`: the first stack scan of a collection runs in
    // `after_trace`, group by group; a later one (the final remark of a
    // budgeted cycle) runs here as always.
    if cells && scan::who() && !WHO_DEFERRED.with(|c| c.replace(true)) {
        return;
    }
    let young = crate::pheap::young_collecting();
    let handles = !young && full_trace::handle_trace_active();
    let started = std::time::Instant::now();
    let (mut words, mut cand, mut malloc_roots, mut no_header) = (0u64, 0u64, 0u64, 0u64);
    let mut by_form = [0u64; 6];
    let half = scan::half_mark();
    scan::for_each_word(&mut |word, at| {
        words += 1;
        if handles && full_trace::observe_handle(word, valid_ptrs) {
            return;
        }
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
    if cells && alloc_point && !roots::conservative_scan_is_effective() {
        seed_births(young);
    }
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
    if telemetry::gc_log_enabled() {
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

/// `PHEAP_KEEPS=live`: the cells of the page heap after a collection, by generation.
pub(super) fn live_line(kind: &str) {
    WHO_DEFERRED.with(|c| c.set(false));
    if scan::keeps() & scan::KEEPS_LIVE == 0 {
        return;
    }
    let (mut cells, mut bytes) = ([0u64; 3], [0u64; 3]);
    crate::pheap::for_each_cell(&mut |cell| {
        let g = match cell.generation {
            crate::pheap::Gen::New => 0,
            crate::pheap::Gen::Survivor => 1,
            crate::pheap::Gen::Old => 2,
        };
        cells[g] += 1;
        bytes[g] += cell.bytes as u64;
    });
    eprintln!(
        "[live] kind={kind} new_cells={} new_bytes={} survivor_cells={} survivor_bytes={} old_cells={} old_bytes={} committed={}",
        cells[0],
        bytes[0],
        cells[1],
        bytes[1],
        cells[2],
        bytes[2],
        crate::pheap::committed_bytes()
    );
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

#[cfg(all(target_arch = "x86_64", target_os = "linux", target_env = "gnu"))]
fn frames_now(frames: &mut Vec<(usize, usize, usize, usize)>) -> bool {
    roots::diag_frames(&mut |pc, sp, fp, function| frames.push((sp, pc, fp, function)))
}

#[cfg(not(all(target_arch = "x86_64", target_os = "linux", target_env = "gnu")))]
fn frames_now(_frames: &mut Vec<(usize, usize, usize, usize)>) -> bool {
    false
}

#[cfg(all(target_arch = "x86_64", target_os = "linux", target_env = "gnu"))]
fn function_slots(function: usize) -> Vec<(u16, i32)> {
    FUNCTION_SLOTS.with(|cache| {
        cache
            .borrow_mut()
            .entry(function)
            .or_insert_with(|| {
                let mut slots = Vec::new();
                roots::diag_function_slots(function, &mut |reg, offset| slots.push((reg, offset)));
                slots.sort_unstable();
                slots.dedup();
                slots
            })
            .clone()
    })
}

#[cfg(not(all(target_arch = "x86_64", target_os = "linux", target_env = "gnu")))]
fn function_slots(_function: usize) -> Vec<(u16, i32)> {
    Vec::new()
}

/// `PHEAP_KEEPS`: the hits `(header, where, form)` as groups in seeding order
/// (the first group LAST, for `pop`). `lo` = the scan origin's rsp; `live` =
/// the addresses of the stack-map root slots of this collection.
fn build_groups(hits: &[(usize, usize, u8)], lo: usize, mut live: Vec<usize>) -> Vec<Group> {
    if scan::who() {
        // By owning frame and form. The frame of a word is the one whose call
        // pushed the nearest return address BELOW the word; that address lies
        // in the frame's function. Seeding order: registers, then the frames
        // from the stack top inward, the entry frame last; within a frame
        // boxed, start, header, interior, end, bias.
        let rets = RETS.with(|r| std::mem::take(&mut *r.borrow_mut()));
        let mut map: BTreeMap<(usize, u8), Group> = BTreeMap::new();
        for &(header, at, form) in hits {
            let (order, detail) = if at < scan::REGS {
                (0, at)
            } else {
                let i = rets.partition_point(|r| r.0 < at);
                if i == 0 {
                    (usize::MAX, 6)
                } else {
                    (usize::MAX - rets[i - 1].0, rets[i - 1].1)
                }
            };
            let g = map.entry((order, form)).or_insert_with(|| Group {
                class: 8 + form,
                detail,
                words: 0,
                cells: Vec::new(),
            });
            g.words += 1;
            g.cells.push((header, form));
        }
        let mut groups: Vec<Group> = map.into_values().collect();
        for g in &mut groups {
            g.cells.sort_unstable();
            g.cells.dedup_by_key(|e| e.0);
        }
        groups.reverse();
        return groups;
    }
    let keeps = scan::keeps();
    let mut map: std::collections::BTreeMap<(u8, usize, usize), Group> = BTreeMap::new();
    let mut add = |class: u8, order: usize, detail: usize, header: usize, form: u8| {
        let g = map.entry((class, order, detail)).or_insert_with(|| Group {
            class,
            detail,
            words: 0,
            cells: Vec::new(),
        });
        g.words += 1;
        g.cells.push((header, form));
    };
    if keeps & scan::KEEPS_CLASS == 0 {
        for &(header, _, form) in hits {
            add(8 + form, 0, 0, header, form);
        }
    } else {
        // Frames from here outward: (sp, pc, fp, function), ascending sp.
        let mut frames: Vec<(usize, usize, usize, usize)> = Vec::new();
        let complete = frames_now(&mut frames);
        let first_js = frames.iter().position(|f| f.3 != 0).unwrap_or(frames.len());
        live.sort_unstable();
        // Every root location any record of a frame's function lists, as an address in that frame.
        let mut map_slots: Vec<usize> = Vec::new();
        for &(sp, _, fp, function) in &frames {
            if function > 1 {
                for (reg, offset) in function_slots(function) {
                    let base = match reg {
                        6 => fp,
                        7 => sp,
                        _ => continue,
                    };
                    map_slots.push(base.wrapping_add(offset as isize as usize));
                }
            }
        }
        map_slots.sort_unstable();
        for &(header, at, form) in hits {
            if at < scan::REGS {
                add(0, at, at, header, form);
                continue;
            }
            let i = frames.partition_point(|f| f.0 <= at);
            if i == 0 || (!complete && i == frames.len()) {
                add(7, 0, 0, header, form);
                continue;
            }
            let (sp, pc, _, function) = frames[i - 1];
            if function != 0 {
                if live.binary_search(&at).is_ok() {
                    add(1, 0, 0, header, form);
                } else if map_slots.binary_search(&at).is_ok() {
                    add(2, 0, 0, header, form);
                } else {
                    add(3, 0, 0, header, form);
                }
            } else if sp < lo {
                add(6, i - 1, pc, header, form);
            } else if i - 1 < first_js {
                add(4, i - 1, pc, header, form);
            } else {
                add(5, i - 1, pc, header, form);
            }
        }
    }
    let mut groups: Vec<Group> = map.into_values().collect();
    for g in &mut groups {
        g.cells.sort_unstable();
        g.cells.dedup_by_key(|e| e.0);
    }
    if keeps & scan::KEEPS_REV == 0 {
        groups.reverse();
    }
    groups
}

/// Seed the next group that has an unmarked cell. False: no group is left.
fn seed_next_group(p: &mut Pending) -> bool {
    while let Some(group) = p.groups.pop() {
        let mut roots = 0u64;
        for &(h, form) in &group.cells {
            match unsafe { seed_cell(h) } {
                Seed::Seeded => {
                    roots += 1;
                    p.by_form[form as usize] += 1;
                }
                Seed::NoHeader => scan::stats().no_header += 1,
                Seed::Marked => {}
            }
        }
        scan::keep_row(group.class, group.detail).words += group.words;
        if roots != 0 {
            p.current = Some((group.class, group.detail, roots));
            return true;
        }
    }
    false
}

/// Called when a trace has run to its end in compare mode. False: cells were
/// seeded, the trace must run again. True: the comparison of this collection
/// is finished.
pub(super) fn after_trace(valid_ptrs: &ValidPointerSet) -> bool {
    if let Some(mut pending) = PENDING.with(|p| p.borrow_mut().take()) {
        if !pending.grouped {
            finish(pending, None);
            return true;
        }
        let now = marked_now();
        if let Some((class, detail, roots)) = pending.current.take() {
            let row = scan::keep_row(class, detail);
            row.roots += roots;
            row.young_cells += now.young_cells.saturating_sub(pending.last.young_cells);
            row.young_bytes += now.young_bytes.saturating_sub(pending.last.young_bytes);
            row.old_cells += now.old_cells.saturating_sub(pending.last.old_cells);
            row.old_bytes += now.old_bytes.saturating_sub(pending.last.old_bytes);
        }
        pending.last = now;
        if seed_next_group(&mut pending) {
            PENDING.with(|p| *p.borrow_mut() = Some(pending));
            return false;
        }
        finish(pending, Some(now));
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
    let handles = !young && full_trace::handle_trace_active();
    let extents = if young { Vec::new() } else { malloc_extents() };
    // (header, where the word was, form)
    let mut hits: Vec<(usize, usize, u8)> = Vec::new();
    let (mut words, mut cand, mut malloc_roots, mut malloc_interior) = (0u64, 0u64, 0u64, 0u64);
    let who = scan::who();
    let mut rets: Vec<(usize, usize)> = Vec::new();
    let (lo, top) = scan::for_each_word(&mut |word, at| {
        words += 1;
        if who && at >= 6 && returns_into_code(word) {
            rets.push((at, word as usize));
            return;
        }
        if handles && full_trace::observe_handle(word, valid_ptrs) {
            return;
        }
        let had = hits.len();
        scan::named(word, &mut |cell, form| {
            hits.push((cell.header as usize, at, form as u8))
        });
        if hits.len() != had || seed_malloc(word, &mut malloc_roots) {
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
    let mut named: Vec<(usize, u8)> = hits.iter().map(|h| (h.0, h.2)).collect();
    named.sort_unstable();
    named.dedup_by_key(|e| e.0);

    // The precise side: every stack-map root's cell is among the named cells.
    let started = std::time::Instant::now();
    let (mut slots, mut cells, mut outside, mut no_cell) = (0u64, 0u64, 0u64, 0u64);
    let mut live: Vec<usize> = Vec::new();
    roots::visit_shadow_stack_root_slots(|slot| {
        slots += 1;
        let at = slot.ptr as usize;
        live.push(at);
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
    let grouped = who || scan::keeps() & (scan::KEEPS_CLASS | scan::KEEPS_FORM) != 0;
    RETS.with(|r| *r.borrow_mut() = rets);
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
        grouped,
        groups: Vec::new(),
        current: None,
        last: before,
    };
    if grouped {
        // What only the scan names, one group at a time.
        pending.groups = build_groups(&hits, lo, live);
        if seed_next_group(&mut pending) {
            pending.seeded = true;
        } else {
            pending.grouped = false;
        }
    } else {
        // What only the scan names: marked and seeded for the second trace.
        for &(h, form) in &named {
            match unsafe { seed_cell(h) } {
                Seed::Seeded => pending.by_form[form as usize] += 1,
                Seed::NoHeader => s.no_header += 1,
                Seed::Marked => {}
            }
        }
        pending.seeded = pending.by_form.iter().sum::<u64>() + malloc_roots != 0;
    }
    if pending.seeded {
        PENDING.with(|p| *p.borrow_mut() = Some(pending));
        return false;
    }
    finish(pending, None);
    true
}

fn finish(p: Pending, after: Option<Marked>) {
    let after = after.unwrap_or_else(|| if p.seeded { marked_now() } else { p.before });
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
    if telemetry::gc_log_enabled() {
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
