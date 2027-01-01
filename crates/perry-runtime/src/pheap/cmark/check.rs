//! `PHEAP_CMARK_CHECK`: the exact trace against the marker's row, the copy of the
//! old cells at t0, and who held a cell the marker missed. No part of the collector.
use super::*;

/// The cell of the t0 copy a word names (reference form, cell start).
pub(super) fn t0_cell(cm: &Cm, word: u64) -> Option<usize> {
    let a = word_addr(word);
    if a & 7 != 0 || a < PAGE {
        return None;
    }
    cm.t0_cells
        .binary_search_by_key(&(a - HEADER), |c| c.0)
        .ok()
        .map(|_| a - HEADER)
}

/// The cell outside the page heap a word named at t0.
fn t0_malloc_cell(cm: &Cm, word: u64) -> Option<usize> {
    let a = word_addr(word);
    (a & 7 == 0 && a >= PAGE && outside(cm, a - HEADER)).then(|| a - HEADER)
}
fn outside(cm: &Cm, header: usize) -> bool {
    cm.t0_malloc.binary_search_by_key(&header, |c| c.0).is_ok()
}
/// Has the marker the cell of t0?
fn t0_marked(cm: &Cm, header: usize) -> bool {
    if outside(cm, header) {
        // SAFETY: a malloc cell of t0 is allocated until the cycle ends.
        return unsafe { crate::gc::mark_state::in_malloc_row(header as *const _) }
            && cm.stack_malloc.binary_search(&header).is_err();
    }
    has_fmark(cm, header)
}

/// What the slot of the t0 copy holds now. A slot outside its cell may be gone: its old word.
fn word_now(cm: &Cm, header: usize, slot: usize, old: u64) -> u64 {
    if (header..cell_end(cm, header).0).contains(&slot) {
        load_word(slot)
    } else {
        old
    }
}

/// R-SLOTS, the detector: what the exact trace says of the cell the marker opens, asked at
/// the same moment. A slot it takes the word of may set a mark; so may each word of an array
/// that grew (`run`: they were its elements, and the trace that ends the cycle sees only
/// where it is now). The number lanes of an object or an array lie in its run and are
/// read: a number whose bits name a cell sets a mark by chance, which is counted apart.
#[inline(never)]
pub(super) fn decide(cm: &mut Cm, header: usize, run: (usize, usize)) {
    let mut decided = std::mem::take(&mut cm.decided);
    decided.clear();
    // SAFETY: a popped cell, on its thread.
    unsafe {
        if (*(header as *const crate::gc::GcHeader)).gc_flags & crate::gc::GC_FLAG_FORWARDED != 0 {
            decided.extend((run.0..run.1).step_by(8).map(|slot| (slot, true)));
        }
        crate::gc::cmark_cell_slots(header, &mut |slots| match slots {
            crate::gc::CellSlots::One(slot, _) => decided.push((slot, true)),
            crate::gc::CellSlots::Run(first, n) => {
                decided.extend((0..n).map(|i| (first + i * 8, true)))
            }
            crate::gc::CellSlots::Numbers(first, n) => {
                decided.extend((0..n).map(|i| (first + i * 8, false)))
            }
        });
        // An array may hold numbers among references: its descriptors name the others only.
        if crate::gc_type_is_array!(type_of(header))
            && let Some(range) = crate::array::gc_element_slot_range((header + HEADER) as *mut _)
        {
            let (first, end) = range.span();
            decided.extend((first..end).step_by(8).map(|slot| (slot, false)));
        }
    }
    // By address; the reference before the number for one slot.
    decided.sort_unstable_by_key(|&(slot, reference)| (slot, !reference));
    cm.decided = decided;
}

/// The word loop of the check: every mark must come from a slot of the exact trace.
#[inline(never)]
pub(super) fn read_run(cm: &mut Cm, from: usize, to: usize) {
    let marks = |cm: &Cm| (cm.live_bytes, cm.malloc_cells, cm.ids.len());
    for at in (from..to).step_by(8) {
        let before = marks(cm);
        visit_word_in::<true>(cm, load_word(at));
        if marks(cm) == before {
            continue;
        }
        let i = cm.decided.partition_point(|&(slot, _)| slot < at);
        match cm.decided.get(i) {
            Some(&(slot, reference)) if slot == at => cm.lanes += !reference as u64,
            _ => cm.stray += 1,
        }
    }
}

/// `PHEAP_CMARK_CHECK=3`, at t0 (the starting collection is over, the program
/// has not run yet): copy the slots of every old cell.
#[inline(never)]
pub(super) fn t0_copy(h: &mut Heap) {
    let (mut cells, mut words) = (
        std::mem::take(&mut h.cm.t0_cells),
        std::mem::take(&mut h.cm.t0_words),
    );
    cells.clear();
    words.clear();
    walk(h, &mut |old, _, at| {
        bits(old, &mut |b| {
            let header = at(b);
            let first = words.len();
            slots::for_each(header, &mut |slot, word| words.push((slot, word)));
            cells.push((header, first, words.len() - first));
        });
    });
    // Cells outside the page heap: whatever the registry held when the cycle started.
    let mut malloc = std::mem::take(&mut h.cm.t0_malloc);
    malloc.clear();
    for &header in &h.cm.malloc {
        let first = words.len();
        slots::for_each(header, &mut |slot, word| words.push((slot, word)));
        malloc.push((header, first, words.len() - first));
    }
    malloc.sort_unstable();
    h.cm.t0_malloc = malloc;
    let cm = &h.cm;
    assert!(
        cells.windows(2).all(|w| w[0].0 < w[1].0),
        "cmark t0 copy: cells out of address order"
    );
    // The marker has not run yet: a cell with `fmark` is on its stack or was born marked.
    let mut pushed: Vec<usize> = cm.stack.iter().map(pushed_header).collect();
    pushed.sort_unstable();
    let promoted: Vec<usize> = cells
        .iter()
        .map(|c| c.0)
        .filter(|&c| has_fmark(cm, c) && pushed.binary_search(&c).is_err())
        .collect();
    // The young survivors (marked, not old), for the stack report only.
    let mut young = std::mem::take(&mut h.cm.t0_young);
    young.clear();
    let mut copy = |header: usize| {
        let first = words.len();
        slots::for_each(header, &mut |slot, word| words.push((slot, word)));
        young.push((header, first, words.len() - first));
    };
    for s in h.regions.iter() {
        let r = Region(s.base);
        let mut p = 1;
        while p < PAGES {
            match r.kind(p) {
                K_SMALL => {
                    let pg = Page(r.page_addr(p));
                    let g = pg.geom();
                    for w in 0..g.bw as usize {
                        bits(
                            row(pg, g, 0, w).load(Relaxed) & !row(pg, g, 1, w).load(Relaxed),
                            &mut |b| {
                                copy(pg.slot_addr(w * 64 + b as usize));
                            },
                        );
                    }
                }
                K_LHEAD => {
                    let run = r.page_addr(p);
                    let st = lstate(run).load(Relaxed);
                    if st & L_MARK != 0 && st & L_AGE == 0 {
                        copy(run + LARGE_HDR);
                    }
                    p += run_pages(run).min(PAGES) - 1;
                }
                _ => {}
            }
            p += 1;
        }
    }
    h.cm.t0_young = young;
    h.cm.t0_promoted = promoted;
    h.cm.t0_origin = super::super::scan::origin_rsp();
    h.cm.t0_weak.clear();
    h.cm.t0_cells = cells;
    h.cm.t0_words = words;
    h.cm.t0_logged = 0;
    let here = 0usize;
    let (sp, bottom) = (
        (&here as *const usize as usize + 7) & !7,
        crate::gc::get_stack_bottom(),
    );
    h.cm.t0_stack.1.clear();
    h.cm.t0_stack.0 = sp;
    let mut a = sp;
    while a < bottom {
        h.cm.t0_stack.1.push(load_word(a));
        a += 8;
    }
}

/// Check mode: the closing step pushed the white old cell `header`. Its report is written
/// by [`write_owed_reports`]; the first eight of a run are.
pub(super) fn owe_stack_report(cm: &mut Cm, header: usize) {
    cm.stack_reports += 1;
    if cm.stack_reports <= 8 {
        cm.owed_reports.push((header, cm.ctx.0));
    }
}
pub(super) fn write_owed_reports(h: &mut Heap) {
    for (header, phase) in std::mem::take(&mut h.cm.owed_reports) {
        closing_stack_report(h, header, phase);
    }
}

/// Check mode: the closing step's stack phase pushed the white old cell
/// `header`. Which stack words name it (start or interior, as the
/// conservative scan resolves them), what those slots held at t0, and the
/// code addresses stored next to each slot (below: a return into the frame's
/// own function; above: the return into its caller).
#[inline(never)]
fn closing_stack_report(h: &mut Heap, header: usize, phase: &str) {
    let cm = &h.cm;
    let mut text: Vec<(usize, usize)> = Vec::new();
    if let (Ok(maps), Ok(exe)) = (
        std::fs::read_to_string("/proc/self/maps"),
        std::fs::read_link("/proc/self/exe"),
    ) {
        let exe = exe.to_string_lossy().into_owned();
        for l in maps
            .lines()
            .filter(|l| l.contains(" r-xp ") && l.ends_with(&exe))
        {
            let mut r = l
                .split(' ')
                .next()
                .unwrap_or("")
                .split('-')
                .map(|x| usize::from_str_radix(x, 16).unwrap_or(0));
            text.push((r.next().unwrap_or(0), r.next().unwrap_or(0)));
        }
    }
    let code = |w: u64| text.iter().any(|r| (r.0..r.1).contains(&(w as usize)));
    let end = cell_end(cm, header).0;
    let here = 0usize;
    let (sp, bottom) = (
        (&here as *const usize as usize + 7) & !7,
        crate::gc::get_stack_bottom(),
    );
    eprintln!(
        "[cmark-stack] cycle={} phase={} cell={header:#x} type={} bytes={} in_t0_copy={} sp={sp:#x} bottom={bottom:#x} t0_stack_from={:#x} text={:x?}",
        cm.cycles + 1,
        phase,
        type_of(header),
        end - header,
        cm.t0_cells.binary_search_by_key(&header, |c| c.0).is_ok(),
        cm.t0_stack.0,
        text
    );
    // Who held it at t0: follow old holders without `fmark` upwards.
    let holders = |list: &[(usize, usize, usize)], child: usize| -> (u64, String) {
        let (want, mut n, mut first) = ((child + HEADER) as u64, 0u64, String::new());
        for &(hd, at, len) in list {
            for k in 0..len {
                if cm.t0_words[at + k].1 & ADDRESS_BITS == want {
                    n += 1;
                    if n <= 2 {
                        first += &format!(
                            " {hd:#x}+{:#x}(type {}, {} words, fmark={}, scanned={}, word now {:#x})",
                            HEADER + 8 * k,
                            type_of(hd),
                            len,
                            has_fmark(cm, hd),
                            cm.scanned_cells.contains(&hd),
                            load_word(hd + HEADER + 8 * k)
                        );
                    }
                }
            }
        }
        (n, first)
    };
    let (mut at, mut seen) = (header, vec![header]);
    for _ in 0..10 {
        let (no, fo) = holders(&cm.t0_cells, at);
        let (nm, fm) = holders(&cm.t0_malloc, at);
        let (ny, fy) = holders(&cm.t0_young, at);
        let at_end = cell_end(cm, at).0;
        let stack_named = cm
            .t0_stack
            .1
            .iter()
            .filter(|&&w| {
                ((w & ADDRESS_BITS) as usize) >= at && ((w & ADDRESS_BITS) as usize) < at_end
            })
            .count();
        let head: Vec<String> =
            cm.t0_cells
                .binary_search_by_key(&at, |c| c.0)
                .ok()
                .map_or(Vec::new(), |i| {
                    let (_, f, n) = cm.t0_cells[i];
                    (0..6.min(n))
                        .map(|j| format!("{:#x}", cm.t0_words[f + j].1))
                        .collect()
                });
        eprintln!(
            "[cmark-stack]   at t0, {at:#x} (type {}, fmark now={}, t0 words {}): old holders={no}{fo}; outside={nm}{fm}; young holders={ny}{fy}; t0 stack words naming it={stack_named}",
            type_of(at),
            t0_marked(cm, at),
            head.join(" ")
        );
        // the next cell up: an old holder at t0 that has no fmark now
        let want = (at + HEADER) as u64;
        let up = cm.t0_cells.iter().find(|&&(hd, f, len)| {
            !seen.contains(&hd)
                && !has_fmark(cm, hd)
                && (0..len).any(|k| cm.t0_words[f + k].1 & ADDRESS_BITS == want)
        });
        match up {
            Some(&(hd, _, _)) => {
                seen.push(hd);
                at = hd;
            }
            None => break,
        }
    }
    if let Some((p, off)) = holder(h, header) {
        eprintln!(
            "[cmark-stack]   now: a reached cell names it: {p:#x}+{off:#x} (type {}, fmark={}, old at t0={}, young survivor at t0={})",
            type_of(p),
            has_fmark(cm, p),
            cm.t0_cells.binary_search_by_key(&p, |c| c.0).is_ok(),
            cm.t0_young.iter().any(|c| c.0 == p)
        );
    } else {
        eprintln!("[cmark-stack]   now: no word of a reached cell names it");
    }
    let mut a = sp;
    while a < bottom {
        let w = load_word(a);
        let p = (w & ADDRESS_BITS) as usize;
        if p >= header && p < end {
            let (mut below, mut above) = (Vec::new(), Vec::new());
            let mut b = a;
            while b > sp && below.len() < 3 {
                b -= 8;
                if code(load_word(b)) {
                    below.push(format!("{:#x}@-{:#x}", load_word(b), a - b));
                }
            }
            let mut b = a + 8;
            while b < bottom && above.len() < 4 {
                if code(load_word(b)) {
                    above.push(format!("{:#x}@+{:#x}", load_word(b), b - a));
                }
                b += 8;
            }
            let t0 = if cm.t0_stack.0 != 0 && a >= cm.t0_stack.0 {
                cm.t0_stack
                    .1
                    .get((a - cm.t0_stack.0) / 8)
                    .map_or("-".into(), |x| format!("{x:#x}"))
            } else {
                "below-t0-copy".to_string()
            };
            eprintln!(
                "[cmark-stack]   slot {a:#x} (sp+{:#x}, bottom-{:#x}) word={w:#x} at_t0={t0} code_below={below:?} code_above={above:?}",
                a - sp,
                bottom - a
            );
        }
        a += 8;
    }
}

/// THE T0-COPY CHECK (`PHEAP_CMARK_CHECK=3`), when a complete cycle closes,
/// before the full collection touches a mark: the snapshot invariant itself.
/// For every cell that was old at t0 and that the marker scanned, every word it held at t0 that named a cell old at t0 must name a cell
/// with `fmark`: the marker read the word, or the store that replaced it
/// logged it. Independent of what the program still holds at the end, so a
/// dropped reference whose log entry was lost shows here and nowhere else.
#[inline(never)]
pub(super) fn t0_check(h: &mut Heap) {
    // A cell that got `fmark` in the starting collection without a push (a
    // promotion or an old birth before t0) is not scanned by the marker: the
    // starting collection's exact trace reported its slots (the start rule), and
    // a word of its cell that is no slot of the object is owed to nobody.
    let mut scanned = h.cm.scanned_cells.clone();
    scanned.sort_unstable();
    let cm = &h.cm;
    let (mut cells, mut refs, mut over, mut viol, mut same, mut unscanned) =
        (0u64, 0u64, 0u64, 0u64, 0u64, 0u64);
    let mut unscanned_white = 0u64;
    let mut classes: std::collections::BTreeMap<(u8, usize, u8, u16), (u64, String)> =
        Default::default();
    for &(header, first, n) in cm.t0_cells.iter().chain(&cm.t0_malloc) {
        if !t0_marked(cm, header) {
            continue;
        }
        // A malloc cell the starting collection marked was scanned by it, slot by slot.
        if !outside(cm, header) && scanned.binary_search(&header).is_err() {
            unscanned += 1;
            // Not a violation by itself (a slack word is owed to nobody): a
            // count that the start rule keeps low and `nopromoslots` raises.
            for k in 0..n {
                if let Some(child) = t0_cell(cm, cm.t0_words[first + k].1) {
                    unscanned_white += !has_fmark(cm, child) as u64;
                }
            }
            continue;
        }
        cells += 1;
        for k in 0..n {
            let (slot, w) = cm.t0_words[first + k];
            let Some(child) = t0_cell(cm, w).or_else(|| t0_malloc_cell(cm, w)) else {
                continue;
            };
            refs += 1;
            let now = word_now(cm, header, slot, w);
            over += (now != w) as u64;
            if t0_marked(cm, child) {
                continue;
            }
            viol += 1;
            same += (now == w) as u64;
            let key = (
                type_of(header),
                slot.wrapping_sub(header).min(0x1000),
                type_of(child),
                (now >> 48) as u16,
            );
            let e = classes.entry(key).or_insert_with(|| {
                let head: Vec<String> = (0..4.min(n)).map(|j| format!("{:#x}", cm.t0_words[first + j].1)).collect();
                (0, format!("first: cell {header:#x} ({n} words) +{:#x} t0={w:#x} now={now:#x} first slots at t0: {}", slot.wrapping_sub(header), head.join(" ")))
            });
            e.0 += 1;
        }
    }
    eprintln!(
        "[cmark-t0] cycle={} t0_cells={} t0_words={} scanned_cells={} fmark_unscanned={} unscanned_refs_white={unscanned_white} refs={} overwritten={} logged_t0={} violations={} same_word={} classes={}",
        cm.cycles,
        cm.t0_cells.len(),
        cm.t0_words.len(),
        cells,
        unscanned,
        refs,
        over,
        cm.t0_logged,
        viol,
        same,
        classes.len()
    );
    for ((pt, off, ct, tag), (n, first)) in &classes {
        eprintln!(
            "[cmark-t0-class]   {n}\tparent type {pt} +{off:#x} -> child type {ct}, now-tag {tag:#06x}\t{first}"
        );
    }
    h.cm.t0_violations += viol;
}

/// `PHEAP_CMARK_CHECK=3`: WHO HELD, AT T0, THE CELLS THE CLOSING STEP SCANS.
/// They were white when marking terminated. If the snapshot argument holds,
/// nothing the marker is owed named them at t0: no cell it scanned, no young
/// survivor, no cell born marked in the starting collection, no word the
/// starting stack scan read, and no weak slot handed one out since. Then only
/// each other and dead cells held them (an island a stale stack word names).
/// Any other holder is an edge the start missed. A count over one run.
#[inline(never)]
pub(super) fn closing_holders_report(h: &mut Heap, scanned_before: usize) {
    let cm = &h.cm;
    let mut closing: Vec<usize> = cm.scanned_cells[scanned_before..].to_vec();
    if closing.is_empty() {
        return;
    }
    closing.sort_unstable();
    let mut scanned: Vec<usize> = cm.scanned_cells[..scanned_before].to_vec();
    scanned.sort_unstable();
    let mut weak = cm.t0_weak.clone();
    weak.sort_unstable();
    // Per closing cell: a bit per class of holder.
    const SCANNED: u8 = 1;
    const YOUNG: u8 = 2;
    const PROMOTED: u8 = 4;
    const STACK: u8 = 8;
    const WEAK: u8 = 16;
    const CLOSING: u8 = 32;
    const WHITE: u8 = 64;
    const BELOW: u8 = 128;
    let mut held = vec![0u8; closing.len()];
    let mut edges = [0u64; 8];
    let mut first: Vec<String> = Vec::new();
    let named = |w: u64| -> Option<usize> {
        let a = word_addr(w);
        if a & 7 != 0 || a < PAGE {
            return None;
        }
        closing.binary_search(&(a - HEADER)).ok()
    };
    for (young, list) in [(false, &cm.t0_cells), (true, &cm.t0_young)] {
        for &(hd, at, len) in list.iter() {
            let class = if young {
                YOUNG
            } else if scanned.binary_search(&hd).is_ok() {
                SCANNED
            } else if cm.t0_promoted.binary_search(&hd).is_ok() {
                PROMOTED
            } else if closing.binary_search(&hd).is_ok() {
                CLOSING
            } else {
                WHITE
            };
            for k in 0..len {
                let (slot, word) = cm.t0_words[at + k];
                let Some(i) = named(word) else {
                    continue;
                };
                held[i] |= class;
                edges[class.trailing_zeros() as usize] += 1;
                if class & (SCANNED | YOUNG | PROMOTED) != 0 && first.len() < 6 {
                    first.push(format!(
                        "holder {hd:#x}+{:#x} (class {class}, type {}, {len} words, fmark now={}, word now {:#x}) -> {:#x} (type {})",
                        slot.wrapping_sub(hd),
                        type_of(hd),
                        has_fmark(cm, hd),
                        word_now(cm, hd, slot, word),
                        closing[i],
                        type_of(closing[i])
                    ));
                }
            }
        }
    }
    // The t0 stack copy, as the conservative scan resolves a word: any address inside the cell.
    for (n, &w) in cm.t0_stack.1.iter().enumerate() {
        let p = (w & ADDRESS_BITS) as usize;
        let i = closing.partition_point(|&c| c <= p);
        if i == 0 || p >= cell_end(cm, closing[i - 1]).0 {
            continue;
        }
        let slot = cm.t0_stack.0 + 8 * n;
        let class = if cm.t0_origin != 0 && slot >= cm.t0_origin {
            STACK
        } else {
            BELOW
        };
        held[i - 1] |= class;
        edges[class.trailing_zeros() as usize] += 1;
        if class == STACK && first.len() < 6 {
            first.push(format!(
                "t0 stack slot {slot:#x} word {w:#x} -> {:#x}+{:#x} (type {})",
                closing[i - 1],
                p - closing[i - 1],
                type_of(closing[i - 1])
            ));
        }
    }
    let mut not_old_at_t0 = 0u64;
    for (i, &c) in closing.iter().enumerate() {
        not_old_at_t0 += cm.t0_cells.binary_search_by_key(&c, |x| x.0).is_err() as u64;
        if weak.binary_search(&c).is_ok() {
            held[i] |= WEAK;
            edges[WEAK.trailing_zeros() as usize] += 1;
        }
    }
    let cells = |bit: u8| held.iter().filter(|&&x| x & bit != 0).count();
    let owed = SCANNED | YOUNG | PROMOTED | STACK | WEAK;
    eprintln!(
        "[cmark-island] cycle={} closing_cells={} pushed={} not_old_at_t0={not_old_at_t0} scanned={}/{} young={}/{} promoted={}/{} stack={}/{} weak={}/{} any_owed={} closing={}/{} white={}/{} below_origin={}/{} no_holder={} t0_origin={:#x}",
        cm.cycles + 1,
        closing.len(),
        cm.closing_pushed,
        cells(SCANNED),
        edges[0],
        cells(YOUNG),
        edges[1],
        cells(PROMOTED),
        edges[2],
        cells(STACK),
        edges[3],
        cells(WEAK),
        edges[4],
        cells(owed),
        cells(CLOSING),
        edges[5],
        cells(WHITE),
        edges[6],
        cells(BELOW),
        edges[7],
        held.iter().filter(|&&x| x == 0).count(),
        cm.t0_origin
    );
    for l in &first {
        eprintln!("[cmark-island-hole]   {l}");
    }
}

/// A reached cell that holds the reference form of `child` in one of its
/// words: `(header, byte offset)`.
fn holder(h: &Heap, child: usize) -> Option<(usize, usize)> {
    let want = (child + HEADER) as u64;
    let mut found = None;
    let mut scan = |header: usize, end: usize| {
        let mut a = header + HEADER;
        while a < end && found.is_none() {
            if load_word(a) & ADDRESS_BITS == want {
                found = Some((header, a - header));
            }
            a += 8;
        }
    };
    for s in h.regions.iter() {
        let r = Region(s.base);
        let mut p = 1;
        while p < PAGES {
            match r.kind(p) {
                K_SMALL => {
                    let pg = Page(r.page_addr(p));
                    let g = pg.geom();
                    for w in 0..g.bw as usize {
                        bits(row(pg, g, 0, w).load(Relaxed), &mut |b| {
                            let c = pg.slot_addr(w * 64 + b as usize);
                            scan(c, c + g.words as usize * 8);
                        });
                    }
                }
                K_LHEAD => {
                    let run = r.page_addr(p);
                    if lstate(run).load(Relaxed) & L_MARK != 0 {
                        scan(
                            run + LARGE_HDR,
                            run + (run_pages(run) * PAGE).min(s.base + s.n * REGION - run),
                        );
                    }
                    p += run_pages(run).min(PAGES) - 1;
                }
                _ => {}
            }
            p += 1;
        }
    }
    found
}

/// THE CLASS TABLE (`PHEAP_CMARK_CHECK=2`): for every missed cell, how the
/// exact trace first reached it. A missed cell whose parent is missed is a
/// consequence; the others are heads, counted per class.
fn classify(h: &mut Heap, missed: &[usize], unmarked: &[usize]) {
    let mut reach = std::mem::take(&mut h.cm.reach);
    reach.sort_unstable();
    let mut scanned = std::mem::take(&mut h.cm.scanned_cells);
    scanned.sort_unstable();
    fn fm_of(cm: &Cm, c: usize) -> Option<bool> {
        match target(cm, c, true) {
            Some(Target::Small(pg, g, i)) => {
                Some(row(pg, g, 3, i >> 6).load(Relaxed) & (1u64 << (i & 63)) != 0)
            }
            Some(Target::Large(run)) => Some(lstate(run).load(Relaxed) & L_FMARK != 0),
            None => None,
        }
    }
    let mut classes: std::collections::BTreeMap<String, (u32, String)> = Default::default();
    let (mut heads, mut consequences) = (0u32, 0u32);
    for &c in missed {
        let Ok(i) = reach.binary_search_by_key(&c, |r| r.0) else {
            classes
                .entry("unrecorded-mark-site".into())
                .or_insert((0, format!("{c:#x}")))
                .0 += 1;
            heads += 1;
            continue;
        };
        let (_, parent, phase, scanner) = reach[i];
        if parent != 0 && missed.binary_search(&parent).is_ok() {
            consequences += 1;
            continue;
        }
        heads += 1;
        let (key, detail) = if parent == 0 {
            (
                format!("root:{phase}/{scanner}:child-type{}", type_of(c)),
                format!("{c:#x}"),
            )
        } else {
            let state = match fm_of(&h.cm, parent) {
                None => "outside-t0-heap",
                Some(true) if scanned.binary_search(&parent).is_ok() => "old-fmark-scanned",
                Some(true) => "old-fmark-born-or-promoted-after-t0",
                Some(false) if unmarked.binary_search(&parent).is_ok() => "old-nofmark-unreached?",
                Some(false) => "young-at-close",
            };
            // The slot: a plain word of the parent's cell that names `c`, and
            // the raw reader's verdict on that word.
            let end = match target(&h.cm, parent, true) {
                Some(_) => extent(&mut h.cm, parent),
                None => parent + HEADER,
            };
            let (mut a, mut slot) = (parent + HEADER, String::from("no-plain-word"));
            while a < end {
                let w = load_word(a);
                if w & ADDRESS_BITS == (c + HEADER) as u64 {
                    let ok =
                        (w & ADDRESS_BITS) as usize & 7 == 0 && target(&h.cm, c, true).is_some();
                    slot = format!("plain-word-{}", if ok { "accepted" } else { "REJECTED" });
                    break;
                }
                a += 8;
            }
            if slot == "no-plain-word"
                && matches!(
                    type_of(parent),
                    crate::gc::GC_TYPE_OBJECT | crate::gc::GC_TYPE_CLOSURE
                )
            {
                slot = format!(
                    "row-{}",
                    crate::object::shapes::cmark_row_word_kind(parent + HEADER, c + HEADER)
                );
            }
            (
                format!(
                    "parent:type{}:{state}:{slot}:child-type{}:{phase}",
                    type_of(parent),
                    type_of(c)
                ),
                format!(
                    "{c:#x} <- {parent:#x}+{:#x} end+{:#x} words {:x?}",
                    a.wrapping_sub(parent),
                    end - parent,
                    (0..((end - parent) / 8).min(6))
                        .map(|i| load_word(parent + 8 * i))
                        .collect::<Vec<u64>>()
                ),
            )
        };
        classes.entry(key).or_insert((0, detail)).0 += 1;
    }
    eprintln!(
        "[cmark-class] cycle={} missed={} heads={heads} consequences={consequences}",
        h.cm.cycles,
        missed.len()
    );
    for (k, (n, first)) in &classes {
        eprintln!("[cmark-class]   {n}\t{k}\tfirst: {first}");
    }
    reach.clear();
    scanned.clear();
    h.cm.reach = reach;
    h.cm.scanned_cells = scanned;
}

/// R-PAIR leaves the values of old keys to the end, whose own trace judges the pairs of
/// every weak map the marker or a young collection met ([`begin_end`]). The exact trace
/// reaches these values too, so the marker's row is asked after the same judgement: the
/// value of a pair whose key has the marker's mark, to the fixpoint. A young key lives
/// here, and an id is taken for live: more values are marked than needed, none less.
#[inline(never)]
pub(super) fn judge_pairs(h: &mut Heap) {
    let mut tables = h.cm.weak.clone();
    tables.sort_unstable();
    tables.dedup();
    tables.retain(|&c| {
        super::super::is_cell_start(c)
            && type_of(c) == crate::gc::GC_TYPE_WEAK_STORAGE
            && (in_row(c) || !super::super::pass::is_old(c as *mut u8))
    });
    loop {
        let before = (h.cm.live_bytes, h.cm.malloc_cells);
        for &c in &tables {
            unsafe {
                let table = (c + HEADER) as *mut crate::weakref::storage::WeakStorage;
                for i in 0..(*table).len as usize {
                    let entry = &*(*table).entries().add(i);
                    if entry.key != crate::value::TAG_UNDEFINED && key_has_mark(&h.cm, entry.key) {
                        visit_word(&mut h.cm, entry.value);
                    }
                }
            }
        }
        while !step(&mut h.cm, usize::MAX) {}
        if before == (h.cm.live_bytes, h.cm.malloc_cells) {
            return;
        }
    }
}
/// The end scans the stack and the registers itself, and gives what the record of every
/// id it finds there names (R-RECORD-EDGES). Such a word may be any small number, or an
/// id left over from an earlier call, so the snapshot need not have it and the marker
/// need not have met it. The old cells without `fmark` that these records lead to are
/// put aside: the end reaches them itself, by the same words.
///
/// Only edges the marker withheld count. An id in a heap cell is offered to the end by
/// the marker alone: if the marker loses it or its edges, the cells stay missed.
///
/// The marker's own loop finds the cells, then its marks on them are taken back: the
/// row, and so the comparison, is what it was. No carrier note is made. (A malloc cell
/// keeps its row bit until the malloc sweep, as all of the cycle do; the exact trace
/// does not read it, and [`t0_check`] leaves out those marked here.)
#[inline(never)]
pub(super) fn judge_stack_ids(h: &mut Heap) {
    use super::super::scan;
    h.cm.stack_ids.clear();
    h.cm.stack_malloc.clear();
    if !h.cm.ids_on
        || h.cm.id_edges.is_empty()
        || h.cm.sab2 & S2_STACKUNASKED != 0
        || !scan::scanning()
        || scan::origin_rsp() == 0
    {
        return;
    }
    let mut words = Vec::new();
    let mut slots = Vec::new();
    let cm = &h.cm;
    scan::for_each_word(&mut |word, at| {
        if crate::gc::is_provider_word(word) && ids::withheld(cm, word) {
            words.push(word);
            slots.push(at);
        }
    });
    if words.is_empty() {
        return;
    }
    let mut cells = Vec::new();
    walk(h, &mut |old, fm, at| {
        bits(old & !fm, &mut |b| cells.push(at(b)));
    });
    let cm = &mut h.cm;
    let (sab, sab2) = (cm.sab, cm.sab2);
    let row = |c: &usize| unsafe { crate::gc::mark_state::in_malloc_row(*c as *const _) };
    // SAFETY (`row`): a malloc cell of t0 is allocated until the cycle ends.
    let mut malloc: Vec<usize> = cm.t0_malloc.iter().map(|c| c.0).collect();
    malloc.retain(|c| !row(c));
    let sums = (cm.live_bytes, cm.live_large, cm.malloc_cells);
    let (scanned, count) = (cm.scanned, cm.cells);
    let (weak, listed) = (cm.weak.len(), cm.scanned_cells.len());
    cm.sab |= SAB_NONOTES;
    // The end asks the registry for the edges, not the marker.
    cm.sab2 &= !S2_NOIDEDGES;
    for &word in &words {
        push_id(cm, word);
    }
    judge_pairs(h);
    cells.retain(|&c| in_row(c));
    for &c in &cells {
        leave_row(c);
    }
    let cm = &mut h.cm;
    (cm.sab, cm.sab2) = (sab, sab2);
    (cm.live_bytes, cm.live_large, cm.malloc_cells) = sums;
    (cm.scanned, cm.cells) = (scanned, count);
    cm.weak.truncate(weak);
    cm.scanned_cells.truncate(listed);
    cm.stack_ids = cells;
    malloc.retain(row);
    cm.stack_malloc = malloc;
    if cm.check == 3 && !cm.stack_malloc.is_empty() {
        stack_id_report(h, &words, &slots);
    }
}
/// `check=3`: the ids of the stack that lead to a malloc cell the marker did not mark: what
/// their slots and the heap held at t0, and who named the cell.
#[cold]
#[inline(never)]
fn stack_id_report(h: &mut Heap, words: &[u64], slots: &[usize]) {
    let cm = &h.cm;
    let (from, stack) = (cm.t0_stack.0, &cm.t0_stack.1);
    eprintln!(
        "[cmark-stack-id] cycle={} malloc_cells={:x?} t0_stack_from={from:#x}",
        cm.cycles + 1,
        cm.stack_malloc
    );
    for (&word, &at) in words.iter().zip(slots).take(4) {
        let record = crate::gc::handle_record_id(word & ADDRESS_BITS);
        let old = (at >= from).then(|| stack.get((at - from) / 8)).flatten();
        let live = |list: &[(usize, usize, usize)]| {
            let cells = list.iter().filter(|c| {
                (cm.t0_words[c.1..c.1 + c.2].iter()).any(|w| {
                    crate::gc::is_provider_word(w.1)
                        && crate::gc::handle_record_id(w.1 & ADDRESS_BITS) == record
                })
            });
            cells.count()
        };
        eprintln!(
            "[cmark-stack-id]   word={word:#x} record={record:#x} slot={at:#x} at_t0={old:x?} same_word_in_t0_stack={} t0 cells with the id: old={} malloc={} young={}",
            stack.iter().filter(|w| **w == word).count(),
            live(&cm.t0_cells),
            live(&cm.t0_malloc),
            live(&cm.t0_young)
        );
    }
    let cell = cm.stack_malloc[0];
    closing_stack_report(h, cell, "stack id");
}
/// Take the mark of the marker off the cell at `header` ([`in_row`]).
fn leave_row(header: usize) {
    if header & (PAGE - 1) == LARGE_HDR {
        lstate(header - LARGE_HDR).fetch_and(!L_FMARK, Relaxed);
        return;
    }
    let pg = Page::of(header);
    let i = pg.slot_of(header);
    pg.fmark(i >> 6).fetch_and(!(1u64 << (i & 63)), Relaxed);
}
/// Has the marker the cell `key` names, an array that grew where it is now?
unsafe fn key_has_mark(cm: &Cm, key: u64) -> bool {
    let mut header = word_addr(key).wrapping_sub(HEADER);
    loop {
        if !super::super::is_cell_start(header) {
            // A malloc cell of t0, or no cell at all (an id, a class, an immortal cell).
            return cm.malloc.binary_search(&header).is_err()
                || crate::gc::mark_state::in_malloc_row(header as *const _);
        }
        if !super::super::pass::is_old(header as *mut u8) || in_row(header) {
            return true;
        }
        let flags = (*(header as *const crate::gc::GcHeader)).gc_flags;
        let next = if flags & crate::gc::GC_FLAG_FORWARDED != 0 {
            crate::gc::forwarding_address(header as *mut _) as usize
        } else {
            0
        };
        if next < PAGE || next - HEADER == header {
            return false;
        }
        header = next - HEADER;
    }
}

/// Is `ty` a kind whose cells name a shape row by a word of their own?
fn carries_row(ty: u8) -> bool {
    crate::gc_type_is_object!(ty) || ty == crate::gc::GC_TYPE_CLOSURE
}

/// THE ROW CHECK (`PHEAP_VERIFY` or `PHEAP_CMARK_CHECK`), at the end of every full collection,
/// by the marker's row or exact, after the rows were retired and before a cell is freed. A
/// cell that stays names a row that is present, and the row's keys, prototype and holder stay.
/// The equality check cannot see a lost row: it compares cells, a row is none, and the exact
/// trace it compares with reads the young cells the end by the row leaves unread. At that end
/// every young cell stays ([`begin_end`]).
pub fn check_rows_after_prune() {
    let h = heap();
    if !(h.verify || h.cm.check != 0) {
        return;
    }
    let (mut lost, mut first) = (0u64, String::new());
    super::super::for_each_cell(&mut |cell| {
        let header = cell.header as usize;
        let ty = type_of(header);
        // SAFETY: an allocated cell, on its thread.
        let forwarded = unsafe { (*(header as *const crate::gc::GcHeader)).gc_flags }
            & crate::gc::GC_FLAG_FORWARDED
            != 0;
        if !carries_row(ty) || forwarded || !super::super::test_mark(cell.header) {
            return;
        }
        // SAFETY: a live object that is not forwarded.
        let fault = unsafe {
            crate::object::shapes::cmark_row_fault(header + HEADER, &|word| {
                let child = word_addr(word).wrapping_sub(HEADER);
                !super::super::is_cell_start(child) || super::super::test_mark(child as *mut u8)
            })
        };
        if let Some(fault) = fault {
            lost += 1;
            if first.is_empty() {
                first = format!(
                    "{header:#x} type={ty} young={}: {fault}",
                    !super::super::is_old(cell.header)
                );
            }
        }
    });
    if lost != 0 {
        fatal(format!(
            "[row-check] FATAL: {lost} live cells lose what their shape row holds (cycle={} by_row={}); first {first}",
            h.cm.cycles, h.judge
        ));
    }
}

/// The plain loop's look-up ([`plain::find`]) against this loop's ([`target`]), for the words
/// the slice is about to read: the check judges the marks of the loop that ships.
pub(super) fn same_lookup(cm: &Cm, from: usize, to: usize) {
    if !cm.probe.reads_descriptors() || cm.ids_on {
        return;
    }
    let (low, high) = cm.malloc_range;
    let malloc = (low, high.saturating_sub(low));
    for at in (from..to).step_by(8) {
        let word = load_word(at);
        let header = word_addr(word).wrapping_sub(HEADER);
        let ships = plain::find(&cm.probe, malloc, word);
        // The large and the malloc way ask `target` and the registry themselves.
        let same = match (&ships, target(cm, header, true)) {
            (plain::Found::Small(p, _, i, _), Some(Target::Small(q, _, j))) => {
                p.0 == q.0 && *i == j
            }
            (plain::Found::Small(..), Some(Target::Large(_))) => false,
            (plain::Found::Nothing, Some(_)) => false,
            _ => true,
        };
        if !same {
            fatal(format!(
                "[cmark-check] FATAL: the plain loop and the other one differ on word {word:#x} at {at:#x}"
            ));
        }
    }
}

/// THE EQUALITY CHECK. Called after the exact stop-the-world trace of the
/// full collection that ends a complete cycle, before anything is freed.
/// missed = old when marking ended, without `fmark`, reached by the exact
/// trace: FATAL. floating = `fmark` and not reached: counted.
pub fn check_after_trace() {
    if !BUILT {
        return;
    }
    let h = heap();
    if !std::mem::replace(&mut h.cm.checking, false) {
        return;
    }
    let unmarked = std::mem::take(&mut h.cm.old_unmarked);
    h.cm.stack_ids
        .retain(|&c| super::super::test_mark(c as *mut u8));
    let missed: Vec<usize> = unmarked
        .iter()
        .copied()
        .filter(|&c| super::super::test_mark(c as *mut u8))
        .filter(|c| h.cm.stack_ids.binary_search(c).is_err())
        .collect();
    let mut floating = 0u64;
    walk(h, &mut |_, fm, at| {
        bits(fm, &mut |b| {
            floating += !super::super::test_mark(at(b) as *mut u8) as u64
        });
    });
    h.cm.floating = floating;
    h.cm.missed += missed.len() as u64;
    eprintln!(
        "[cmark] cycle={} marked={} floating={} missed={} old_unmarked={} cells_scanned={} scanned_bytes={} handed_bytes={} start_pushes={} logged={} over_cell={} closing_pushed={} closing_cells={} abandoned={}",
        h.cm.cycles,
        h.cm.marked,
        floating,
        missed.len(),
        unmarked.len(),
        h.cm.cells,
        h.cm.scanned,
        h.cm.handed,
        h.cm.pushed_at_start,
        h.cm.logged,
        h.cm.over_cell,
        h.cm.closing_pushed,
        h.cm.closing_cells,
        h.cm.abandoned
    );
    eprintln!(
        "[cmark-c2] cycle={} row_roots={} closing_refused={} owed={} stack_ids={} stray={} lanes={} floating_share={:.3}",
        h.cm.cycles,
        h.cm.row_roots,
        h.cm.closing_refused,
        h.cm.owed,
        h.cm.stack_ids.len(),
        h.cm.stray,
        h.cm.lanes,
        floating as f64 / (h.cm.marked as f64).max(1.0)
    );
    if h.cm.stray != 0 {
        let msg = format!(
            "[cmark-check] FATAL: {} marks came from words that are no slots (R-SLOTS)",
            h.cm.stray
        );
        if h.cm.check == 1 {
            clear_fmark(h);
            fatal(msg);
        }
        eprintln!("{msg} (PHEAP_CMARK_CHECK=2: going on)");
    }
    if !missed.is_empty() && h.cm.check >= 2 {
        classify(h, &missed, &unmarked);
    }
    if !missed.is_empty() {
        // One path per kind of missed cell: the chain of holders up to a cell
        // that has `fmark`, is young, or is named by no in-cell word.
        let mut by_type = [0u32; 256];
        let mut first = String::new();
        let had_fmark = |c: usize| has_fmark(&h.cm, c);
        for &c in &missed {
            by_type[type_of(c) as usize] += 1;
            if by_type[type_of(c) as usize] != 1 {
                continue;
            }
            let words = super::super::cell_of(c).map_or(0, |x| x.bytes / 8);
            let mut line = format!(
                "[cmark-check] old cell {c:#x} (type {}, {} words, header {:#018x}) is reached by the exact trace and has no fmark; path:",
                type_of(c),
                words,
                load_word(c)
            );
            let (mut at, mut seen) = (c, vec![c]);
            loop {
                match holder(h, at) {
                    None => {
                        line += " <- no in-cell word of a reached cell names it (a root, a shape-row edge or a program-scanned kind)";
                        break;
                    }
                    Some((p, off)) => {
                        let (fm, old) = (had_fmark(p), unmarked.binary_search(&p).is_ok());
                        line += &format!(
                            " <- {p:#x}+{off:#x} (type {}, {})",
                            type_of(p),
                            if fm {
                                "fmark"
                            } else if old {
                                "old, no fmark"
                            } else {
                                "young or born after t0"
                            }
                        );
                        if fm || !old || seen.contains(&p) {
                            break;
                        }
                        seen.push(p);
                        at = p;
                    }
                }
            }
            line.push('\n');
            first += &line;
        }
        let kinds: Vec<String> = by_type
            .iter()
            .enumerate()
            .filter(|x| *x.1 != 0)
            .map(|(t, n)| format!("type{t}={n}"))
            .collect();
        eprint!("{first}");
        let msg = format!(
            "[cmark-check] FATAL: {} old cells missed by the marker: {}",
            missed.len(),
            kinds.join(" ")
        );
        if h.cm.check == 1 {
            clear_fmark(h);
            fatal(msg);
        }
        eprintln!("{msg} (PHEAP_CMARK_CHECK=2: going on)");
    }
    clear_fmark(h);
    h.cm.old_unmarked = unmarked;
}
