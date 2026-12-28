//! The full collection's marker.
//!
//! One marker object per heap, with its own mark row (`fmark`, the fourth
//! bitmap row of a small page and `L_FMARK` of a large run's state byte). It
//! is advanced in slices on the program thread; the same `step`
//! is what a helper thread will call, so every word
//! the marker shares with the program is read or written through an atomic
//! view here, with these orderings:
//!
//! - `fmark`: `fetch_or(Relaxed)` on both sides (marker; program at old
//!   births and promotions). A bit only ever goes 0 -> 1 during a cycle and
//!   the pushed address travels with the push, so no ordering stronger than
//!   Relaxed carries information.
//! - `mark`/`age` rows, the page class byte, the region kind byte, the large
//!   state byte: `load(Relaxed)` by the marker; they are hints that only
//!   decide whether a word is followed (M2), never a bound of a read.
//! - cell words: [`load_word`], the ONE racy read.
//!
//! Cycle: `Idle -> Starting` (a full was asked for) `-> Marking` (the next
//! young collection ended: the start rule pushed every old cell a root word or
//! a slot of a traced cell named) `-> Done` (stack empty and the log chunk
//! flushed) `-> Idle` (the next full collection begins: `close`).
//!
//! The cycle's end is the existing stop-the-world full collection, exact trace
//! included: nothing is freed by `fmark` yet. Under `PHEAP_CMARK_CHECK`
//! that exact trace is the equality check: an old cell it reaches that has no
//! `fmark` is fatal; cells with `fmark` it does not reach are counted.

use std::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, Ordering::Relaxed};

use super::classes::{GEOM, Geom, PAGE, SMALL_CLASSES};
use super::large::{L_AGE, L_FMARK, L_MARK, LARGE_HDR, run_pages, run_state};
use super::page::Page;
use super::region::{K_LHEAD, K_LTAIL, K_SMALL, PAGES, REGION, Region};
use super::{Heap, Mode, heap};

/// THE COMPILE WORD. False: no `fmark` row (the three-row page geometry) and
/// every hook below is dead code. The run-time word is `PHEAP_CMARK=1`.
pub const BUILT: bool = true;

/// A value word's address part (the tag bits are dropped without a decode,
/// as `gc::pheap_cycle::young_after` does).
const ADDRESS_BITS: u64 = 0x0000_FFFF_FFFF_FFFF;
const HEADER: usize = crate::gc::GC_HEADER_SIZE;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Phase {
    Idle,
    /// A full was asked for: the next young collection is t0.
    Starting,
    Marking,
    /// Marking has terminated; the next collection is the stop-the-world end.
    Done,
}

pub const SAB_NOSTART: u8 = 1;
pub const SAB_NOYOUNGSNAP: u8 = 2;
pub const SAB_NOBORNMARK: u8 = 4;
pub const SAB_EARLYEND: u8 = 8;
pub const SAB_NOVALIDATE: u8 = 16;
/// The starting collection keeps the young-only scope of the logged root tables.
pub const SAB_YOUNGSCOPE: u8 = 32;
/// No closing step.
pub const SAB_NOCLOSE: u8 = 64;
/// A young collection inside a cycle closes the log (as before the fix).
pub const SAB_MINORDISARM: u8 = 128;

/// Threads whose starting young collection is tracing (the start rule is in
/// force there). Read by the trace's "already marked" exits: one relaxed load.
static STARTING: AtomicU32 = AtomicU32::new(0);

#[inline(always)]
pub fn starting_anywhere() -> bool {
    BUILT && STARTING.load(Relaxed) != 0
}

/// THE START RULE needs every root word, old targets included: the starting
/// young collection walks the logged root tables whole, as a full does.
#[inline]
pub fn start_scans_whole_tables() -> bool {
    starting_anywhere() && {
        let h = heap();
        h.cm.starting && h.cm.sab & SAB_YOUNGSCOPE == 0
    }
}

/// Check mode, during the exact trace: its position, for the class table.
#[inline]
pub fn checking() -> bool {
    BUILT && heap().cm.checking
}
pub fn ctx_phase(name: &'static str) {
    heap().cm.ctx = (name, "", 0);
}
pub fn ctx_scanner(name: &'static str) {
    heap().cm.ctx.1 = name;
}
#[inline]
pub fn ctx_parent(h: *mut Heap, header: usize) {
    unsafe { (*h).cm.ctx.2 = header };
}
/// The exact trace marked `header` (check mode only).
#[inline(never)]
pub(super) fn reached(h: &mut Heap, header: usize) {
    if h.cm.check == 2 && h.cm.old_unmarked.binary_search(&header).is_ok() {
        let (phase, scanner, parent) = h.cm.ctx;
        h.cm.reach.push((header, parent, phase, scanner));
    }
}

pub(super) struct Cm {
    /// `PHEAP_CMARK`, `PHEAP_CMARK_CHECK` (1: fatal, 2: report and go on),
    /// `PHEAP_FULL_EVERY`, `PHEAP_CMARK_LOG`, the sabotage words.
    pub on: bool,
    pub check: u8,
    pub full_every: usize,
    pub log: bool,
    pub sab: u8,
    pub phase: Phase,
    /// The starting young collection is tracing.
    pub starting: bool,
    /// THE CLOSING STEP is running: the young collection at the cycle's end
    /// feeds the marker as the starting one did (`starting` is set with it).
    pub closing: bool,
    /// Cells the closing step pushed (roots and slots of young cells that
    /// name a white old cell) and cells it scanned; the largest of a run.
    pub closing_pushed: u64,
    pub closing_cells: u64,
    pub closing_cells_max: u64,
    /// `fmark` is in use: from the starting collection to `close`. Old births
    /// and promotions set it.
    pub live: bool,
    /// Headers of cells with `fmark` that are still to be scanned.
    stack: Vec<usize>,
    /// The partly scanned cell: next word and end. Equal: none.
    cur: usize,
    cur_end: usize,
    /// The mappings at t0, by address: `(base, regions)`.
    spans: Vec<(usize, usize)>,
    /// Bytes of old cells scanned and bytes handed out by refills since t0
    /// (the slice rule: scanned >= handed at every refill).
    pub scanned: usize,
    pub handed: usize,
    /// `PHEAP_CMARK_CHECK`, between `close` and the comparison: the old cells
    /// that had no `fmark` when marking ended, by address.
    old_unmarked: Vec<usize>,
    pub checking: bool,
    /// Check mode: where the exact trace is (root phase, scanner, the cell
    /// being scanned), how it first reached each cell of `old_unmarked`
    /// `(cell, parent, phase, scanner)`, and the cells the marker scanned.
    ctx: (&'static str, &'static str, usize),
    reach: Vec<(usize, usize, &'static str, &'static str)>,
    scanned_cells: Vec<usize>,
    pub cycles: u64,
    pub abandoned: u64,
    pub pushed_at_start: u64,
    pub logged: u64,
    pub cells: u64,
    pub over_cell: u64,
    pub marked: u64,
    pub floating: u64,
    pub missed: u64,
}

impl Cm {
    pub const NEW: Cm = Cm {
        on: false,
        check: 0,
        full_every: 0,
        log: false,
        sab: 0,
        phase: Phase::Idle,
        starting: false,
        closing: false,
        closing_pushed: 0,
        closing_cells: 0,
        closing_cells_max: 0,
        live: false,
        stack: Vec::new(),
        cur: 0,
        cur_end: 0,
        spans: Vec::new(),
        scanned: 0,
        handed: 0,
        old_unmarked: Vec::new(),
        checking: false,
        ctx: ("", "", 0),
        reach: Vec::new(),
        scanned_cells: Vec::new(),
        cycles: 0,
        abandoned: 0,
        pushed_at_start: 0,
        logged: 0,
        cells: 0,
        over_cell: 0,
        marked: 0,
        floating: 0,
        missed: 0,
    };

    pub fn read_env(&mut self) {
        let word = |n: &str| std::env::var(n).ok().filter(|v| !v.is_empty() && v != "0");
        self.on |= BUILT && word("PHEAP_CMARK").is_some();
        if let Some(v) = word("PHEAP_CMARK_CHECK") {
            self.check = if v == "2" { 2 } else { 1 };
        }
        self.log |= word("PHEAP_CMARK_LOG").is_some();
        if let Some(n) = word("PHEAP_FULL_EVERY").and_then(|v| v.parse::<usize>().ok()) {
            self.full_every = n;
        }
        if let Ok(v) = std::env::var("PHEAP_SABOTAGE") {
            for n in v.split(',') {
                self.sab |= match n {
                    "nostart" => SAB_NOSTART,
                    "noyoungsnap" => SAB_NOYOUNGSNAP,
                    "nobornmark" => SAB_NOBORNMARK,
                    "earlyend" => SAB_EARLYEND,
                    "novalidate" => SAB_NOVALIDATE,
                    "youngscope" => SAB_YOUNGSCOPE,
                    "noclose" => SAB_NOCLOSE,
                    "minordisarm" => SAB_MINORDISARM,
                    _ => 0,
                };
            }
        }
    }
}

fn fatal(msg: String) -> ! {
    if cfg!(test) {
        panic!("{msg}");
    }
    eprintln!("{msg}");
    std::process::abort();
}

/// THE racy read: a word of a cell the program may be storing
/// into. Either the old or the new value; both are handled by M2 and M3.
#[inline(always)]
fn load_word(addr: usize) -> u64 {
    unsafe { AtomicU64::from_ptr(addr as *mut u64).load(Relaxed) }
}

/// Bitmap word `w` of row `row` (0 mark, 1 age, 2 born, 3 fmark) of a page
/// whose geometry is `g`.
#[inline(always)]
fn row(pg: Page, g: &Geom, row: usize, w: usize) -> &'static AtomicU64 {
    unsafe { AtomicU64::from_ptr((pg.0 + 8 + 8 * (row * g.bw as usize + w)) as *mut u64) }
}
#[inline(always)]
fn lstate(run: usize) -> &'static AtomicU8 {
    unsafe { AtomicU8::from_ptr(run_state(run)) }
}

#[derive(Clone, Copy)]
enum Target {
    Small(Page, &'static Geom, usize),
    Large(usize),
}

/// M2, first half: the cell slot `header` names, by the mappings of t0, the
/// region's kind byte and the page's class byte. `strict`: only a cell start.
fn target(cm: &Cm, header: usize, strict: bool) -> Option<Target> {
    let i = cm.spans.partition_point(|s| s.0 + s.1 * REGION <= header);
    let &(base, _) = cm.spans.get(i)?;
    if header < base {
        return None;
    }
    let large = |run: usize| {
        (header == run + LARGE_HDR || (!strict && header > run + LARGE_HDR))
            .then_some(Target::Large(run))
    };
    if header - base >= REGION {
        return large(base + PAGE);
    }
    let r = Region(base);
    let p = Region::page_index(header);
    match unsafe { AtomicU8::from_ptr(r.kind_ptr(p)).load(Relaxed) } {
        K_SMALL => {
            let pg = Page::of(header);
            let class = unsafe { AtomicU8::from_ptr((pg.0 + 2) as *mut u8).load(Relaxed) } as usize;
            if class >= SMALL_CLASSES {
                return None;
            }
            let g = &GEOM[class];
            let (hb, bytes) = (g.hdr_words as usize * 8, g.words as usize * 8);
            let off = header - pg.0;
            if off < hb {
                return None;
            }
            let i = (off - hb) / bytes;
            if i >= g.nslots as usize || (strict && hb + i * bytes != off) {
                return None;
            }
            Some(Target::Small(pg, g, i))
        }
        K_LHEAD => large(header & !(PAGE - 1)),
        K_LTAIL if !strict => large(r.page_addr(r.head(p))),
        _ => None,
    }
}

/// M2, second half, and the mark: an OLD cell without `fmark` gets it and is
/// pushed. Young and free slots are skipped.
fn shade(cm: &mut Cm, t: Target) -> bool {
    let validate = cm.sab & SAB_NOVALIDATE == 0;
    match t {
        Target::Small(pg, g, i) => {
            let (w, b) = (i >> 6, 1u64 << (i & 63));
            if validate && row(pg, g, 0, w).load(Relaxed) & row(pg, g, 1, w).load(Relaxed) & b == 0
            {
                return false;
            }
            if row(pg, g, 3, w).fetch_or(b, Relaxed) & b != 0 {
                return false;
            }
            cm.stack
                .push(pg.0 + g.hdr_words as usize * 8 + i * g.words as usize * 8);
        }
        Target::Large(run) => {
            let s = lstate(run).load(Relaxed);
            if validate && (s & L_MARK == 0 || s & L_AGE == 0) {
                return false;
            }
            if lstate(run).fetch_or(L_FMARK, Relaxed) & L_FMARK != 0 {
                return false;
            }
            cm.stack.push(run + LARGE_HDR);
        }
    }
    true
}

/// A word read from a cell or taken from the log: followed only if it names
/// the start of an old cell (the reference form is `header + GC_HEADER_SIZE`).
#[inline]
fn visit_word(cm: &mut Cm, word: u64) {
    let a = (word & ADDRESS_BITS) as usize;
    if a & 7 != 0 || a < PAGE {
        return;
    }
    let strict = cm.sab & SAB_NOVALIDATE == 0;
    if let Some(t) = target(cm, a - HEADER, strict) {
        shade(cm, t);
    }
}

/// M1: the end of the cell at `header`, from the page (class table) or the
/// run header cut to its mapping; never from the object.
fn extent(cm: &mut Cm, header: usize) -> usize {
    match target(cm, header, false) {
        Some(Target::Small(pg, g, i)) => {
            pg.0 + g.hdr_words as usize * 8 + (i + 1) * g.words as usize * 8
        }
        Some(Target::Large(run)) => {
            let i = cm.spans.partition_point(|s| s.0 + s.1 * REGION <= run);
            let (base, n) = cm.spans[i];
            let (claimed, room) = (run_pages(run) * PAGE, base + n * REGION - run);
            if claimed > room {
                cm.over_cell += 1;
            }
            run + claimed.min(room)
        }
        None => header + HEADER,
    }
}

/// Scan at most `budget` words. True when the stack is empty and no cell is
/// partly scanned (the caller then runs the termination test).
pub(super) fn step(cm: &mut Cm, mut budget: usize) -> bool {
    loop {
        if cm.cur == cm.cur_end {
            let Some(header) = cm.stack.pop() else {
                return true;
            };
            if cm.check == 2 {
                cm.scanned_cells.push(header);
            }
            cm.cur = header + HEADER;
            cm.cur_end = extent(cm, header).max(cm.cur);
            cm.scanned += HEADER;
            cm.cells += 1;
        }
        while cm.cur < cm.cur_end {
            if budget == 0 {
                return false;
            }
            let w = load_word(cm.cur);
            cm.cur += 8;
            cm.scanned += 8;
            budget -= 1;
            visit_word(cm, w);
        }
    }
}

/// The termination test, on the program thread: flush the local
/// log chunk; marking is complete if the stack is still empty.
fn try_finish(h: &mut Heap) -> bool {
    if h.cm.sab & SAB_EARLYEND == 0 {
        crate::gc::cmark_log_flush();
    }
    if h.cm.stack.is_empty() && h.cm.cur == h.cm.cur_end {
        h.cm.phase = Phase::Done;
        return true;
    }
    false
}

/// THE PROGRAM-THREAD DRIVER: a refill handed out `bytes`. The marker must have scanned as
/// many bytes of old cells since t0 as refills have handed out since t0.
#[inline(never)]
pub(super) fn slice(h: &mut Heap, bytes: usize) {
    h.cm.handed += bytes;
    let owed = h.cm.handed.saturating_sub(h.cm.scanned) / 8;
    if owed != 0 && step(&mut h.cm, owed) {
        try_finish(h);
    }
}

/// The marker run to completion (a synchronous full: `gc()`, out of memory).
pub fn run_to_end() {
    let h = heap();
    match h.cm.phase {
        Phase::Marking => loop {
            step(&mut h.cm, usize::MAX);
            if try_finish(h) {
                break;
            }
        },
        // The young collection that was to start the cycle did not run.
        Phase::Starting => {
            h.cm.phase = Phase::Idle;
        }
        _ => {}
    }
}

/// Ask for a cycle: the next young collection is its start. False when the
/// word is off or a cycle exists.
pub fn request_start() -> bool {
    let h = heap();
    h.read_env();
    if !h.cm.on || h.cm.phase != Phase::Idle {
        return false;
    }
    h.cm.phase = Phase::Starting;
    true
}

pub fn on() -> bool {
    if !BUILT {
        return false;
    }
    let h = heap();
    h.read_env();
    h.cm.on
}
pub fn phase() -> Phase {
    heap().cm.phase
}

/// `begin_young`, after the runs are closed.
pub(super) fn at_begin_young(h: &mut Heap) {
    if h.cm.phase == Phase::Idle
        && h.cm.full_every != 0
        && (h.youngs + 1) % h.cm.full_every as u64 == 0
    {
        h.cm.phase = Phase::Starting;
    }
    if h.cm.phase != Phase::Starting {
        return;
    }
    if h.cm.check != 0 {
        walk(h, &mut |_, f, _| {
            if f != 0 {
                fatal("[cmark-check] FATAL: an fmark bit is set before the cycle starts".into());
            }
        });
    }
    h.cm.spans.clear();
    h.cm.spans.extend(h.regions.iter().map(|s| (s.base, s.n)));
    h.cm.stack.clear();
    h.cm.scanned_cells.clear();
    h.cm.reach.clear();
    h.cm.ctx = ("before-roots", "", 0);
    (h.cm.cur, h.cm.cur_end) = (0, 0);
    (
        h.cm.scanned,
        h.cm.handed,
        h.cm.cells,
        h.cm.logged,
        h.cm.pushed_at_start,
    ) = (0, 0, 0, 0, 0);
    (h.cm.closing_pushed, h.cm.closing_cells) = (0, 0);
    h.cm.starting = true;
    h.cm.live = true;
    STARTING.fetch_add(1, Relaxed);
}

/// `finish_young`: t0. The program resumes with the log open.
pub(super) fn at_finish_young(h: &mut Heap) {
    if !h.cm.starting {
        return;
    }
    h.cm.starting = false;
    STARTING.fetch_sub(1, Relaxed);
    if h.cm.closing {
        return;
    }
    h.cm.pushed_at_start = h.cm.stack.len() as u64;
    h.cm.phase = Phase::Marking;
    crate::gc::cmark_log_open(true);
}

/// THE START RULE: the starting young collection's trace met `header`, a cell
/// start, from a root word (`root`) or from a slot of a cell it scans. An old
/// one gets `fmark` and is pushed.
#[inline(never)]
pub fn start_edge(header: usize, root: bool) {
    let h = heap();
    if !h.cm.starting || h.cm.sab & (if root { SAB_NOSTART } else { SAB_NOYOUNGSNAP }) != 0 {
        return;
    }
    if let Some(t) = target(&h.cm, header, true) {
        shade(&mut h.cm, t);
    }
}

/// A word the program logged before overwriting it (M3), on the program thread.
pub fn logged(bits: u64) {
    let h = heap();
    if matches!(h.cm.phase, Phase::Marking | Phase::Done) {
        h.cm.logged += 1;
        visit_word(&mut h.cm, bits);
    }
}
pub fn marking() -> bool {
    BUILT && matches!(heap().cm.phase, Phase::Marking | Phase::Done)
}

/// The log belongs to the marker from t0 to `close`: a young collection
/// inside the cycle must not close it when its own barrier is taken down.
pub fn owns_log() -> bool {
    BUILT && {
        let h = heap();
        matches!(h.cm.phase, Phase::Marking | Phase::Done) && h.cm.sab & SAB_MINORDISARM == 0
    }
}

/// THE CLOSING STEP, on the program thread, at the collection
/// that ends the cycle. The young collection the caller runs next reports
/// every root word and every slot of a live young cell that names an old cell
/// (the start rule again); [`end_closing`] then scans what that added. Its work
/// is the roots, the live young cells and the white old cells they name.
pub fn begin_closing() -> bool {
    let h = heap();
    if h.cm.phase != Phase::Done || h.cm.closing || h.cm.sab & SAB_NOCLOSE != 0 {
        return false;
    }
    h.cm.closing = true;
    h.cm.starting = true;
    STARTING.fetch_add(1, Relaxed);
    true
}
pub fn closing() -> bool {
    BUILT && heap().cm.closing
}
pub fn end_closing() {
    let h = heap();
    if h.cm.starting {
        h.cm.starting = false;
        STARTING.fetch_sub(1, Relaxed);
    }
    h.cm.closing = false;
    if h.cm.phase != Phase::Done {
        return;
    }
    if h.cm.sab & SAB_EARLYEND == 0 {
        crate::gc::cmark_log_flush();
    }
    h.cm.closing_pushed = h.cm.stack.len() as u64;
    let before = h.cm.cells;
    while !(h.cm.stack.is_empty() && h.cm.cur == h.cm.cur_end) {
        step(&mut h.cm, usize::MAX);
        if h.cm.sab & SAB_EARLYEND == 0 {
            crate::gc::cmark_log_flush();
        }
    }
    h.cm.closing_cells = h.cm.cells - before;
    h.cm.closing_cells_max = h.cm.closing_cells_max.max(h.cm.closing_cells);
}
/// The cycle cannot be closed (no young collection can run now): the full
/// collection that follows finds it incomplete and drops it.
pub fn abandon() {
    let h = heap();
    if h.cm.phase == Phase::Done {
        h.cm.phase = Phase::Marking;
    }
}

/// BORN MARKED: a cell that becomes old while `fmark` is in use (old birth,
/// promotion) is exempt from the cycle.
#[inline]
pub(super) fn born_small(h: &Heap, pg: Page, i: usize) {
    if h.cm.live && h.cm.sab & SAB_NOBORNMARK == 0 {
        pg.fmark(i >> 6).fetch_or(1u64 << (i & 63), Relaxed);
    }
}
#[inline]
pub(super) fn born_large(h: &Heap, run: usize) {
    if h.cm.live && h.cm.sab & SAB_NOBORNMARK == 0 {
        lstate(run).fetch_or(L_FMARK, Relaxed);
    }
}

/// Every small bitmap word and large run of the heap: `f(old, fmark, at)`
/// with `at(bit)` = the header address of that bit's cell; a large run is one
/// call with bit 0. Returns nothing; `f` may clear `fmark` through [`clear`].
fn walk(h: &Heap, f: &mut dyn FnMut(u64, u64, &dyn Fn(u32) -> usize)) {
    for s in h.regions.iter() {
        let r = Region(s.base);
        let mut p = 1;
        while p < PAGES {
            match r.kind(p) {
                K_SMALL => {
                    let pg = Page(r.page_addr(p));
                    let g = pg.geom();
                    for w in 0..g.bw as usize {
                        let old = row(pg, g, 0, w).load(Relaxed) & row(pg, g, 1, w).load(Relaxed);
                        let fm = row(pg, g, 3, w).load(Relaxed);
                        if old | fm != 0 {
                            f(old, fm, &|b| pg.slot_addr(w * 64 + b as usize));
                        }
                    }
                }
                K_LHEAD => {
                    let run = r.page_addr(p);
                    let s = lstate(run).load(Relaxed);
                    let bit = |x: bool| x as u64;
                    f(
                        bit(s & L_MARK != 0 && s & L_AGE != 0),
                        bit(s & L_FMARK != 0),
                        &|_| run + LARGE_HDR,
                    );
                    p += run_pages(run).min(PAGES) - 1;
                }
                _ => {}
            }
            p += 1;
        }
    }
}

fn clear_fmark(h: &Heap) {
    for s in h.regions.iter() {
        let r = Region(s.base);
        let mut p = 1;
        while p < PAGES {
            match r.kind(p) {
                K_SMALL => {
                    let pg = Page(r.page_addr(p));
                    let g = pg.geom();
                    for w in 0..g.bw as usize {
                        if row(pg, g, 3, w).load(Relaxed) != 0 {
                            row(pg, g, 3, w).store(0, Relaxed);
                        }
                    }
                }
                K_LHEAD => {
                    let run = r.page_addr(p);
                    lstate(run).fetch_and(!L_FMARK, Relaxed);
                    p += run_pages(run).min(PAGES) - 1;
                }
                _ => {}
            }
            p += 1;
        }
    }
}

fn bits(mut word: u64, f: &mut dyn FnMut(u32)) {
    while word != 0 {
        f(word.trailing_zeros());
        word &= word - 1;
    }
}

/// `begin_full`, before a mark is cleared: the cycle ends here, complete
/// (`Done`) or abandoned (a full collection arrived first).
pub(super) fn close(h: &mut Heap) {
    if !h.cm.live && h.cm.phase == Phase::Idle {
        return;
    }
    if h.cm.starting {
        h.cm.starting = false;
        STARTING.fetch_sub(1, Relaxed);
    }
    if matches!(h.cm.phase, Phase::Marking | Phase::Done) {
        crate::gc::cmark_log_open(false);
    }
    let complete = h.cm.phase == Phase::Done;
    h.cm.closing = false;
    h.cm.phase = Phase::Idle;
    h.cm.live = false;
    h.cm.stack.clear();
    (h.cm.cur, h.cm.cur_end) = (0, 0);
    if !complete {
        h.cm.abandoned += 1;
        clear_fmark(h);
        return;
    }
    h.cm.cycles += 1;
    h.cm.checking = h.cm.check != 0;
    let (mut marked, mut unmarked) = (0u64, std::mem::take(&mut h.cm.old_unmarked));
    unmarked.clear();
    let checking = h.cm.checking;
    walk(h, &mut |old, fm, at| {
        marked += fm.count_ones() as u64;
        if checking {
            if fm & !old != 0 {
                fatal(format!(
                    "[cmark-check] FATAL: fmark on a cell that is not old: {:#x}",
                    at((fm & !old).trailing_zeros())
                ));
            }
            bits(old & !fm, &mut |b| unmarked.push(at(b)));
        }
    });
    h.cm.marked = marked;
    h.cm.old_unmarked = unmarked;
    if !checking {
        clear_fmark(h);
        if h.cm.log {
            eprintln!(
                "[cmark] cycle={} marked={} cells_scanned={} scanned_bytes={} handed_bytes={} start_pushes={} logged={} over_cell={} closing_pushed={} closing_cells={}",
                h.cm.cycles,
                marked,
                h.cm.cells,
                h.cm.scanned,
                h.cm.handed,
                h.cm.pushed_at_start,
                h.cm.logged,
                h.cm.over_cell,
                h.cm.closing_pushed,
                h.cm.closing_cells
            );
        }
    }
}

fn type_of(header: usize) -> u8 {
    unsafe { *(header as *const u8) }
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

/// THE EQUALITY CHECK. Called after the exact stop-the-world trace of the
/// full collection that ends a complete cycle, before anything is freed.
/// missed = old when marking ended, without `fmark`, reached by the exact
/// trace: FATAL. floating = `fmark` and not reached: counted.
pub fn check_after_trace() {
    let h = heap();
    if !std::mem::replace(&mut h.cm.checking, false) {
        return;
    }
    let unmarked = std::mem::take(&mut h.cm.old_unmarked);
    let missed: Vec<usize> = unmarked
        .iter()
        .copied()
        .filter(|&c| super::test_mark(c as *mut u8))
        .collect();
    let mut floating = 0u64;
    walk(h, &mut |_, fm, at| {
        bits(fm, &mut |b| {
            floating += !super::test_mark(at(b) as *mut u8) as u64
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
    if !missed.is_empty() && h.cm.check == 2 {
        classify(h, &missed, &unmarked);
    }
    if !missed.is_empty() {
        // One path per kind of missed cell: the chain of holders up to a cell
        // that has `fmark`, is young, or is named by no in-cell word.
        let mut by_type = [0u32; 256];
        let mut first = String::new();
        let had_fmark = |c: usize| match target(&h.cm, c, true) {
            Some(Target::Small(pg, g, i)) => {
                row(pg, g, 3, i >> 6).load(Relaxed) & (1u64 << (i & 63)) != 0
            }
            Some(Target::Large(run)) => lstate(run).load(Relaxed) & L_FMARK != 0,
            None => false,
        };
        for &c in &missed {
            by_type[type_of(c) as usize] += 1;
            if by_type[type_of(c) as usize] != 1 {
                continue;
            }
            let words = super::cell_of(c).map_or(0, |x| x.bytes / 8);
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

/// Unit tests: the words, set directly.
#[cfg(test)]
pub fn configure(on: bool, check: u8, sab: u8) {
    let h = heap();
    h.read_env();
    (h.cm.on, h.cm.check, h.cm.sab) = (on, check, sab);
}
#[cfg(test)]
pub fn step_words(k: usize) -> bool {
    let h = heap();
    assert!(h.mode == Mode::Idle);
    h.cm.phase == Phase::Marking && step(&mut h.cm, k)
}
#[cfg(test)]
pub fn stats() -> (u64, u64, u64) {
    let h = heap();
    (h.cm.cycles, h.cm.marked, h.cm.floating)
}

const _: () = assert!(Mode::Idle as u8 != Mode::Young as u8);
