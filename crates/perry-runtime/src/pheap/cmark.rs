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
//! - a malloc cell's mark: `fetch_or(Relaxed)` on its header's flag byte
//!   (`mark_state::set_malloc_row`).
//!
//! CELLS OUTSIDE THE PAGE HEAP (`gc_malloc`: native handles, promises with
//! hooks, large closures and flat strings, interpreter functions) belong to
//! the cycle as old cells do. The authority is the malloc registry: its rows at
//! t0 are copied (`Cm::malloc`), as the mappings are (`Cm::spans`), and the mark
//! is a bit of the cell's own header. A word that names a row marks the cell and
//! pushes it, and the marker scans it in its slices, so the end finds it done.
//! No malloc cell is freed or moved before the cycle's end (only a full
//! collection sweeps them; `gc_realloc` copies while a cycle is open).
//! A malloc birth inside the cycle is marked and never scanned, by the reasoning
//! of an old birth of the page heap: each word stored into it was reachable at
//! t0 (so it is reached from there, or logged when its slot was overwritten or
//! read from a weak place), or names a cell born since, which is marked itself
//! or young. A malloc parent of a young cell is on the remembered list, birth
//! stores included (`gc::newborn_parent_needs_barrier`).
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

use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed};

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

mod lap;
mod words;
pub use lap::lap;
pub use words::*;

/// WHAT THE CLOSING STEP MAY FEED THE MARKER (`PHEAP_CMARK_OWED`, a list of
/// the names in [`Cm::read_env`]).
/// By the snapshot argument the marker is owed nothing at the end; the
/// conservative stack scan stays because a stale stack word cannot be told
/// from a live one. `stack` is the default (`all` = roots, tables and young
/// cells too); with the late marker (`PHEAP_CMARK_LATE`) it is THE DROPPER DETECTOR: a heap
/// edge dropped without a log entry, or a log cut short, is then no longer
/// repaired by the closing collection's root, table and young-cell reports and
/// shows as missed in the equality check.
pub const OW_STACK: u16 = 1;
pub const OW_SLOTS: u16 = 2;
pub const OW_TABLES: u16 = 4;
pub const OW_LEGACY: u16 = 8;
pub const OW_REMSET: u16 = 16;
pub const OW_IMAGE: u16 = 32;
/// A root-form report outside the root phases (mark tests of the trace's tail).
pub const OW_LATE: u16 = 64;
/// A slot of a live young cell that names an old cell.
pub const OW_YOUNG: u16 = 128;
const OW_ALL: u16 = 255;

fn phase_bit(name: &str) -> u16 {
    match name {
        "conservative_stack" => OW_STACK,
        "mutable_slots" => OW_SLOTS,
        "mutable_registered_scanners" => OW_TABLES,
        "legacy_registered_scanners" => OW_LEGACY,
        "remembered_set" => OW_REMSET,
        "image_cells" => OW_IMAGE,
        _ => OW_LATE,
    }
}

/// THE HAND-OVER QUEUE: the program thread's full log
/// chunks, in; the marker takes them all at once. The store path never comes
/// here: a store pushes on its thread's chunk (`gc::barrier::satb`), and the
/// mutex is taken once per chunk handed over and once per take. `words` lets
/// the marker and the termination test see "empty" without the lock.
pub(super) struct Inbox {
    chunks: Mutex<Vec<Vec<u64>>>,
    words: AtomicUsize,
}
impl Inbox {
    const NEW: Inbox = Inbox {
        chunks: Mutex::new(Vec::new()),
        words: AtomicUsize::new(0),
    };
    fn put(&self, chunk: Vec<u64>) {
        let n = chunk.len();
        let mut q = self.chunks.lock().unwrap_or_else(|e| e.into_inner());
        q.push(chunk);
        self.words.fetch_add(n, Relaxed);
    }
    fn take(&self) -> Vec<Vec<u64>> {
        if self.words.load(Relaxed) == 0 {
            return Vec::new();
        }
        let mut q = self.chunks.lock().unwrap_or_else(|e| e.into_inner());
        self.words.store(0, Relaxed);
        std::mem::take(&mut *q)
    }
    fn is_empty(&self) -> bool {
        self.words.load(Relaxed) == 0
    }
}

/// The program thread hands its log chunk to the marker and gets an empty one
/// of the same capacity back. Returns the number of words handed. `read_now`: a
/// store filled the chunk (a drain asks from inside the marker's own calls).
pub fn hand_over(chunk: &mut Vec<u64>, read_now: bool) -> usize {
    let n = chunk.len();
    if n == 0 {
        return 0;
    }
    let h = heap();
    // `earlyend`: the end takes no log. A chunk handed over once marking has
    // terminated (by the closing collection's drain, or a full chunk of the
    // program between the termination test and the end) is lost.
    let cut = h.cm.sab & SAB_EARLYEND != 0 && (h.cm.phase == Phase::Done || h.cm.closing);
    if !matches!(h.cm.phase, Phase::Marking | Phase::Done) || h.cm.sab & SAB_NOLOG != 0 || cut {
        chunk.clear();
        return n;
    }
    // Between collections the marker is on this thread: it reads the chunk at
    // once, so the store that fills a chunk pays for its words. Queued, the
    // words of every store since the last slice wait for one slice, and those
    // of every store since marking terminated for the end's pause.
    if read_now && h.mode == Mode::Idle && h.cm.late == 0 {
        read_log(&mut h.cm, chunk);
        chunk.clear();
        return n;
    }
    let cap = chunk.capacity();
    h.cm.inbox
        .put(std::mem::replace(chunk, Vec::with_capacity(cap)));
    n
}

/// The marker's side of the hand-over: every chunk in the queue.
fn take_log(cm: &mut Cm) {
    for chunk in cm.inbox.take() {
        read_log(cm, &chunk);
    }
}
/// The old cells a chunk names are marked and pushed.
fn read_log(cm: &mut Cm, chunk: &[u64]) {
    cm.logged += chunk.len() as u64;
    for &w in chunk {
        if cm.check == 3 {
            cm.t0_logged += t0_cell(cm, w).is_some() as u64;
        }
        visit_word(cm, w);
    }
}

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
/// The trace tells the marker which cell it scans: in check mode, and in a
/// starting collection under the sabotage word that needs the parent.
#[inline]
pub(super) fn wants_parent(h: &Heap) -> bool {
    h.cm.checking || (h.cm.starting && h.cm.sab & SAB_NOPROMOSLOTS != 0)
}
pub fn ctx_phase(name: &'static str) {
    let h = heap();
    h.cm.ctx = (name, "", 0);
    h.cm.root_bit = phase_bit(name);
}
pub fn ctx_scanner(name: &'static str) {
    heap().cm.ctx.1 = name;
}
#[inline]
pub(super) fn ctx_parent(h: *mut Heap, header: usize) {
    unsafe { (*h).cm.ctx.2 = header };
}
/// The exact trace marked `header` (check mode only).
#[inline(never)]
pub(super) fn reached(h: &mut Heap, header: usize) {
    if h.cm.check >= 2 && h.cm.old_unmarked.binary_search(&header).is_ok() {
        let (phase, scanner, parent) = h.cm.ctx;
        h.cm.reach.push((header, parent, phase, scanner));
    }
}

pub(super) struct Cm {
    /// `PHEAP_CMARK`, `PHEAP_CMARK_CHECK` (1: fatal, 2: report and go on, 3: 2 and the t0 copy),
    /// `PHEAP_FULL_EVERY`, `PHEAP_CMARK_LOG`, the sabotage words.
    pub on: bool,
    pub check: u8,
    pub full_every: usize,
    pub log: bool,
    /// `PHEAP_YOUNG_LOG`: one line per young collection (the young-size rule's inputs, pages per class).
    pub young_log: bool,
    pub sab: u32,
    /// `PHEAP_CMARK_OWED` and the root phase the collection is in (an `OW_*` bit).
    pub owed: u16,
    root_bit: u16,
    /// `PHEAP_CMARK_LATE=n` (THE LATE MARKER, a check word): the marker scans
    /// nothing in its slices and the cycle ends at the n-th young-collection
    /// request after t0, where the whole mark runs at once. The marker is then
    /// as late as a helper thread may ever be, so every reference of t0 that
    /// the program overwrites in between reaches it through the log or not at
    /// all: with `PHEAP_CMARK_OWED=stack` a cut or dropped log shows as missed.
    pub late: usize,
    late_left: usize,
    pub closing_refused: u64,
    /// Bytes of old cells with `fmark` (the old bytes when the cycle ends), and
    /// the cells the ending collection reached itself.
    pub live_bytes: usize,
    /// The share of it in large objects (`super::large_share`).
    pub live_large: usize,
    pub end_cells: u64,
    /// Young cells the end scanned, its weak holders aside: none.
    pub end_young_cells: u64,
    /// Weak holders the marker met: not scanned here, because a weak slot is no
    /// edge; the ending collection's own trace scans them.
    weak: Vec<usize>,
    /// `PHEAP_CMARK_END=exact`: the cycle ends in the exact full collection, as under a check word.
    exact_end: bool,
    /// Unit tests of the exact end came first; a test of the other end asks for it.
    pub end_in_tests: bool,
    pub row_roots: u64,
    inbox: Inbox,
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
    /// The malloc registry at t0: header addresses, sorted by the marker's
    /// first step, and their lowest and highest (empty: no address is between).
    malloc: Vec<usize>,
    malloc_sorted: bool,
    malloc_range: (usize, usize),
    /// Addresses in that range met before the rows are sorted.
    malloc_later: Vec<usize>,
    /// Malloc cells the marker marked.
    pub malloc_cells: u64,
    /// HANDLE IDS (Fetch, the shared pool). An id is no address: its record is
    /// a table row the provider releases when a full trace met no word that
    /// names it. Every id the marker reads in a cell or takes from the log, and
    /// every id the starting collection meets, is noted here and offered to the
    /// provider in the trace that ends the cycle. An id registered since the
    /// last such trace is young there and needs no word. Raw words count too,
    /// so a small number can keep an id for a cycle.
    ids: Vec<u64>,
    /// A provider was registered at t0.
    ids_on: bool,
    /// Bytes of old cells scanned and bytes handed out by refills since t0
    /// (the slice rule: scanned >= handed at every refill).
    pub scanned: usize,
    pub handed: usize,
    /// The old bytes at t0 and one band of the full's trigger more.
    grow_limit: usize,
    /// External bytes ever born on this thread; at t0, those held.
    ext_born: usize,
    ext_t0: usize,
    /// Old bytes born since t0, promotions included.
    old_born: usize,
    /// Bytes ever handed out, heap and external: at t0, and where the growth
    /// past the baseline begins (the last cycle's t0, or an exact full).
    out_t0: usize,
    out_base: usize,
    /// What a cycle that ended says of its births ([`take_growth`]).
    growth: Option<(usize, usize)>,
    /// At t0: that reading, and the old bytes of the page heap.
    t0_old_bytes: usize,
    /// `PHEAP_CMARK_LOG`: the longest slice of the cycle.
    slice_max_us: u64,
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
    /// THE T0 COPY (`PHEAP_CMARK_CHECK=3` only; empty otherwise, and no part
    /// of the collector): every cell that was old at t0, by address, as
    /// `(header, first word in t0_words, words)`, and its words as they were.
    t0_cells: Vec<(usize, usize, usize)>,
    t0_words: Vec<u64>,
    /// Check 3: the young survivors of the starting collection, in the same form (their words are in `t0_words`).
    t0_young: Vec<(usize, usize, usize)>,
    /// Check 3: the machine stack at t0, `(lowest address, words)`, for the
    /// closing step's stack report; `stack_reports`: lines printed so far.
    t0_stack: (usize, Vec<u64>),
    stack_reports: u32,
    /// Check 3: the cells of `t0_cells` that had `fmark` at t0 without a push
    /// (promoted or born old in the starting collection: the marker never
    /// scans them), by address; the lowest address the starting collection's
    /// stack scan read; the old cells a weak read handed out while white.
    t0_promoted: Vec<usize>,
    t0_origin: usize,
    t0_weak: Vec<usize>,
    pub t0_violations: u64,
    t0_logged: u64,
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

/// The range of an empty registry.
const NO_MALLOC: (usize, usize) = (usize::MAX, 0);

impl Cm {
    pub const NEW: Cm = Cm {
        on: false,
        check: 0,
        full_every: 0,
        log: false,
        young_log: false,
        sab: 0,
        owed: OW_STACK,
        root_bit: OW_LATE,
        late: 0,
        late_left: 0,
        closing_refused: 0,
        live_bytes: 0,
        live_large: 0,
        end_cells: 0,
        end_young_cells: 0,
        weak: Vec::new(),
        exact_end: false,
        end_in_tests: false,
        row_roots: 0,
        inbox: Inbox::NEW,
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
        malloc: Vec::new(),
        malloc_sorted: false,
        malloc_range: NO_MALLOC,
        malloc_later: Vec::new(),
        malloc_cells: 0,
        ids: Vec::new(),
        ids_on: false,
        scanned: 0,
        handed: 0,
        grow_limit: 0,
        ext_born: 0,
        ext_t0: 0,
        old_born: 0,
        out_t0: 0,
        out_base: 0,
        growth: None,
        t0_old_bytes: 0,
        slice_max_us: 0,
        old_unmarked: Vec::new(),
        checking: false,
        ctx: ("", "", 0),
        reach: Vec::new(),
        scanned_cells: Vec::new(),
        t0_cells: Vec::new(),
        t0_words: Vec::new(),
        t0_young: Vec::new(),
        t0_stack: (0, Vec::new()),
        stack_reports: 0,
        t0_promoted: Vec::new(),
        t0_origin: 0,
        t0_weak: Vec::new(),
        t0_violations: 0,
        t0_logged: 0,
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

    /// The cycle ends in the exact full collection: under a check word, whose
    /// comparison it is, or by name.
    fn exact(&self) -> bool {
        self.exact_end || self.check != 0 || cfg!(test) && !self.end_in_tests
    }

    pub fn read_env(&mut self) {
        let word = |n: &str| std::env::var(n).ok().filter(|v| !v.is_empty() && v != "0");
        self.young_log |= word("PHEAP_YOUNG_LOG").is_some();
        self.on |= BUILT && word("PHEAP_CMARK").is_some();
        if let Some(v) = word("PHEAP_CMARK_CHECK") {
            self.check = match v.as_str() {
                "2" => 2,
                "3" => 3,
                _ => 1,
            };
        }
        self.log |= word("PHEAP_CMARK_LOG").is_some();
        self.exact_end |= word("PHEAP_CMARK_END").is_some_and(|v| v == "exact");
        if let Some(n) = word("PHEAP_FULL_EVERY").and_then(|v| v.parse::<usize>().ok()) {
            self.full_every = n;
        }
        if let Ok(v) = std::env::var("PHEAP_SABOTAGE") {
            for n in v.split(',') {
                let word = WORDS.iter().find(|(word, _)| *word == n);
                self.sab |= word.map_or(0, |(_, bit)| *bit);
            }
        }
        if let Some(n) = word("PHEAP_CMARK_LATE").and_then(|v| v.parse::<usize>().ok()) {
            self.late = n;
        }
        if let Some(v) = word("PHEAP_CMARK_OWED") {
            self.owed = 0;
            for n in v.split(',') {
                self.owed |= match n {
                    "stack" => OW_STACK,
                    "slots" => OW_SLOTS,
                    "tables" => OW_TABLES,
                    "legacy" => OW_LEGACY,
                    "remset" => OW_REMSET,
                    "image" => OW_IMAGE,
                    "late" => OW_LATE,
                    "young" => OW_YOUNG,
                    "all" => OW_ALL,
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

/// The address a word names as a reference: its low 48 bits, or for a growing
/// string its cell (that form stores the address shifted).
#[inline(always)]
fn word_addr(word: u64) -> usize {
    if crate::value::is_growing_string_bits(word) {
        return crate::value::heap_ref_addr(word);
    }
    (word & ADDRESS_BITS) as usize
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
    // Most words that are no reference (a double, a small number) lie outside all
    // mappings: they need no search.
    let (low, high) = (cm.spans.first()?, cm.spans.last()?);
    if header < low.0 || header >= high.0 + high.1 * REGION {
        return None;
    }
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

/// A large young run died in a young collection inside the cycle and its own
/// mapping goes back to the system. The marker can still meet its address (a
/// logged word, a slack word), so the mapping leaves the marker's view first;
/// what is mapped there later was born after t0. (A helper thread must not be
/// between the look-up in [`target`] and the read that follows it.)
pub(super) fn mapping_leaves(h: &mut Heap, base: usize) {
    if h.cm.live {
        h.cm.spans.retain(|s| s.0 != base);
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
            cm.live_bytes += g.words as usize * 8;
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
            cm.live_bytes += run_pages(run) * PAGE;
            cm.live_large += super::large_share(run_pages(run));
            cm.stack.push(run + LARGE_HDR);
        }
    }
    true
}

/// A word read from a cell or taken from the log: followed only if it names
/// the start of an old cell (the reference form is `header + GC_HEADER_SIZE`).
#[inline]
fn visit_word(cm: &mut Cm, word: u64) {
    if cm.ids_on && crate::gc::is_provider_word(word) {
        push_id(cm, word);
        return;
    }
    let a = word_addr(word);
    if a & 7 != 0 || a < PAGE {
        return;
    }
    let strict = cm.sab & SAB_NOVALIDATE == 0;
    let header = a - HEADER;
    if let Some(t) = target(cm, header, strict) {
        shade(cm, t);
    } else if header >= cm.malloc_range.0 && header <= cm.malloc_range.1 {
        visit_malloc(cm, header);
    }
}

/// Note a handle id. When the list is full its repeats go first, so it stays
/// within twice the number of ids that exist.
fn push_id(cm: &mut Cm, word: u64) {
    if cm.ids.len() == cm.ids.capacity() {
        cm.ids.sort_unstable();
        cm.ids.dedup();
    }
    cm.ids.push(word & ADDRESS_BITS);
}
/// The starting collection met the handle word `bits`.
pub fn note_id(bits: u64) {
    let cm = &mut heap().cm;
    if cm.ids_on {
        push_id(cm, bits);
    }
}
/// The ids of the cycle that is ending.
pub fn take_ids() -> Vec<u64> {
    let mut ids = std::mem::take(&mut heap().cm.ids);
    ids.sort_unstable();
    ids.dedup();
    ids
}
fn note_ids(cm: &mut Cm) {
    cm.ids = Vec::new();
    cm.ids_on = cm.sab & SAB_NOIDS == 0 && crate::gc::has_handle_provider();
    crate::gc::note_handle_ids(cm.ids_on);
}

/// An address between the lowest and the highest malloc cell of t0: if it is
/// a row of the registry, the cell is marked, and pushed when its payload holds
/// references.
#[inline(never)]
fn visit_malloc(cm: &mut Cm, header: usize) {
    if !cm.malloc_sorted {
        cm.malloc_later.push(header);
        return;
    }
    if cm.malloc.binary_search(&header).is_err() {
        return;
    }
    // A row of t0: the cell is allocated until the cycle ends.
    unsafe {
        if crate::gc::mark_state::set_malloc_row(header as *mut _) {
            return;
        }
        cm.malloc_cells += 1;
        if crate::gc::cmark_malloc_has_edges(header as *mut _) {
            cm.stack.push(header);
        }
    }
}

/// The marker's first work of a cycle: the registry's rows by address, then
/// what was met before.
#[inline(never)]
fn sort_malloc(cm: &mut Cm) {
    cm.malloc.sort_unstable();
    cm.malloc_sorted = true;
    for header in std::mem::take(&mut cm.malloc_later) {
        visit_malloc(cm, header);
    }
}

/// `at_begin_young` of the starting collection: no malloc cell is born before
/// t0 any more, and none is freed before the cycle ends.
fn copy_malloc_registry(cm: &mut Cm) {
    forget_malloc(cm);
    if cm.sab & SAB_NOMALLOC != 0 {
        return;
    }
    let (rows, range, check) = (&mut cm.malloc, &mut cm.malloc_range, cm.check != 0);
    crate::gc::for_each_malloc_header(|header| {
        if check && unsafe { crate::gc::mark_state::in_malloc_row(header) } {
            fatal("[cmark-check] FATAL: a malloc cell is marked before the cycle starts".into());
        }
        let header = header as usize;
        *range = (range.0.min(header), range.1.max(header));
        rows.push(header);
    });
}
fn forget_malloc(cm: &mut Cm) {
    (cm.malloc, cm.malloc_later) = (Vec::new(), Vec::new());
    (cm.malloc_sorted, cm.malloc_range) = (false, NO_MALLOC);
}

/// The starting collection marked the malloc cell at `header` and scans it
/// itself, with the start rule for its slots: it is reachable at t0. (The
/// closing collection of the exact end leaves an unmarked one to the marker.)
#[inline(never)]
pub fn start_malloc(header: *mut crate::gc::GcHeader) {
    let cm = &heap().cm;
    if cm.starting && !cm.closing && cm.sab & SAB_NOMALLOC == 0 {
        unsafe { crate::gc::mark_state::set_malloc_row(header) };
    }
}

/// The header flag of a malloc cell born now: marked while a cycle is open. Not
/// in a full collection, whose sweep would not see the cell and leave the mark
/// behind.
#[inline]
pub fn malloc_birth_flag() -> u8 {
    if !BUILT {
        return 0;
    }
    let h = heap();
    if h.cm.live && h.mode != Mode::Full && h.cm.sab & SAB_NOMALLOC == 0 {
        crate::gc::mark_state::MALLOC_ROW
    } else {
        0
    }
}

/// A cycle is open: its rows name malloc cells by address, so none may move.
pub fn holds_malloc_rows() -> bool {
    BUILT && heap().cm.live
}

/// M1: the end of the cell at `header`, from the page (class table) or the
/// run header cut to its mapping; never from the object.
fn extent(cm: &mut Cm, header: usize) -> usize {
    let (end, over) = cell_end(cm, header);
    cm.over_cell += over as u64;
    end
}
/// `(end, the run header claimed more than its mapping)`.
fn cell_end(cm: &Cm, header: usize) -> (usize, bool) {
    match target(cm, header, false) {
        Some(Target::Small(pg, g, i)) => (
            pg.0 + g.hdr_words as usize * 8 + (i + 1) * g.words as usize * 8,
            false,
        ),
        Some(Target::Large(run)) => {
            let i = cm.spans.partition_point(|s| s.0 + s.1 * REGION <= run);
            let (base, n) = cm.spans[i];
            let (claimed, room) = (run_pages(run) * PAGE, base + n * REGION - run);
            (run + claimed.min(room), claimed > room)
        }
        // The marker's stack holds page cells and rows of the malloc registry.
        None => unsafe {
            let size = (*(header as *const crate::gc::GcHeader)).size as usize;
            (header + (size & !7).max(HEADER), false)
        },
    }
}
fn has_fmark(cm: &Cm, header: usize) -> bool {
    match target(cm, header, true) {
        Some(Target::Small(pg, g, i)) => {
            row(pg, g, 3, i >> 6).load(Relaxed) & (1u64 << (i & 63)) != 0
        }
        Some(Target::Large(run)) => lstate(run).load(Relaxed) & L_FMARK != 0,
        None => false,
    }
}
/// The cell of the t0 copy a word names (reference form, cell start).
fn t0_cell(cm: &Cm, word: u64) -> Option<usize> {
    let a = word_addr(word);
    if a & 7 != 0 || a < PAGE {
        return None;
    }
    cm.t0_cells
        .binary_search_by_key(&(a - HEADER), |c| c.0)
        .ok()
        .map(|_| a - HEADER)
}

/// `PHEAP_CMARK_CHECK=3`, at t0 (the starting collection is over, the program
/// has not run yet): copy the words of every old cell.
#[inline(never)]
fn t0_copy(h: &mut Heap) {
    let (mut cells, mut words) = (
        std::mem::take(&mut h.cm.t0_cells),
        std::mem::take(&mut h.cm.t0_words),
    );
    cells.clear();
    words.clear();
    let cm = &h.cm;
    walk(h, &mut |old, _, at| {
        bits(old, &mut |b| {
            let header = at(b);
            let (first, mut a, end) = (words.len(), header + HEADER, cell_end(cm, header).0);
            while a < end {
                words.push(load_word(a));
                a += 8;
            }
            cells.push((header, first, words.len() - first));
        });
    });
    assert!(
        cells.windows(2).all(|w| w[0].0 < w[1].0),
        "cmark t0 copy: cells out of address order"
    );
    // The marker has not run yet: a cell with `fmark` is on its stack or was born marked.
    let mut pushed = cm.stack.clone();
    pushed.sort_unstable();
    let promoted: Vec<usize> = cells
        .iter()
        .map(|c| c.0)
        .filter(|&c| has_fmark(cm, c) && pushed.binary_search(&c).is_err())
        .collect();
    // The young survivors (marked, not old), for the stack report only.
    let mut young = std::mem::take(&mut h.cm.t0_young);
    young.clear();
    let mut copy = |header: usize, end: usize| {
        let (first, mut a) = (words.len(), header + HEADER);
        while a < end {
            words.push(load_word(a));
            a += 8;
        }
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
                                let c = pg.slot_addr(w * 64 + b as usize);
                                copy(c, c + g.words as usize * 8);
                            },
                        );
                    }
                }
                K_LHEAD => {
                    let run = r.page_addr(p);
                    let st = lstate(run).load(Relaxed);
                    if st & L_MARK != 0 && st & L_AGE == 0 {
                        copy(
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
    h.cm.t0_young = young;
    h.cm.t0_promoted = promoted;
    h.cm.t0_origin = super::scan::origin_rsp();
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

/// Check mode: the closing step's stack phase pushed the white old cell
/// `header`. Which stack words name it (start or interior, as the
/// conservative scan resolves them), what those slots held at t0, and the
/// code addresses stored next to each slot (below: a return into the frame's
/// own function; above: the return into its caller).
#[inline(never)]
fn closing_stack_report(h: &mut Heap, header: usize) {
    h.cm.stack_reports += 1;
    if h.cm.stack_reports > 8 {
        return;
    }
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
        cm.ctx.0,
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
                if cm.t0_words[at + k] & ADDRESS_BITS == want {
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
                        .map(|j| format!("{:#x}", cm.t0_words[f + j]))
                        .collect()
                });
        eprintln!(
            "[cmark-stack]   at t0, {at:#x} (type {}, fmark now={}, t0 words {}): old holders={no}{fo}; young holders={ny}{fy}; t0 stack words naming it={stack_named}",
            type_of(at),
            has_fmark(cm, at),
            head.join(" ")
        );
        // the next cell up: an old holder at t0 that has no fmark now
        let want = (at + HEADER) as u64;
        let up = cm.t0_cells.iter().find(|&&(hd, f, len)| {
            !seen.contains(&hd)
                && !has_fmark(cm, hd)
                && (0..len).any(|k| cm.t0_words[f + k] & ADDRESS_BITS == want)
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
fn t0_check(h: &mut Heap) {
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
    for &(header, first, n) in &cm.t0_cells {
        if !has_fmark(cm, header) {
            continue;
        }
        if scanned.binary_search(&header).is_err() {
            unscanned += 1;
            // Not a violation by itself (a slack word is owed to nobody): a
            // count that the start rule keeps low and `nopromoslots` raises.
            for k in 0..n {
                if let Some(child) = t0_cell(cm, cm.t0_words[first + k]) {
                    unscanned_white += !has_fmark(cm, child) as u64;
                }
            }
            continue;
        }
        cells += 1;
        for k in 0..n {
            let w = cm.t0_words[first + k];
            let Some(child) = t0_cell(cm, w) else {
                continue;
            };
            refs += 1;
            let now = load_word(header + HEADER + 8 * k);
            over += (now != w) as u64;
            if has_fmark(cm, child) {
                continue;
            }
            viol += 1;
            same += (now == w) as u64;
            let key = (
                type_of(header),
                (HEADER + 8 * k).min(0x1000),
                type_of(child),
                (now >> 48) as u16,
            );
            let e = classes.entry(key).or_insert_with(|| {
                let head: Vec<String> = (0..4.min(n)).map(|j| format!("{:#x}", cm.t0_words[first + j])).collect();
                (0, format!("first: cell {header:#x} ({n} words) +{:#x} t0={w:#x} now={now:#x} cell words at t0: {}", HEADER + 8 * k, head.join(" ")))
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

/// Scan at most `budget` words. True when the stack is empty and no cell is
/// partly scanned (the caller then runs the termination test).
pub(super) fn step(cm: &mut Cm, mut budget: usize) -> bool {
    if !cm.malloc_sorted {
        sort_malloc(cm);
    }
    loop {
        if cm.cur == cm.cur_end {
            if !cm.inbox.is_empty() {
                take_log(cm);
            }
            let Some(header) = cm.stack.pop() else {
                return true;
            };
            if cm.check >= 2 {
                cm.scanned_cells.push(header);
            }
            unsafe { follow_row(cm, header) };
            if !cm.exact() && unsafe { crate::weakref::is_weak_holder_header(header as *mut _) } {
                cm.weak.push(header);
                continue;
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
    take_log(&mut h.cm);
    if h.cm.stack.is_empty() && h.cm.cur == h.cm.cur_end && h.cm.inbox.is_empty() {
        h.cm.phase = Phase::Done;
        // An answer "nothing is due" was given for an open cycle.
        crate::gc::trigger_watermark::retire_trigger_watermark();
        return true;
    }
    false
}

/// THE PROGRAM-THREAD DRIVER: `bytes` were handed out, by a refill or outside the heap
/// ([`external_born`]). The marker scans the larger of two shares: as many bytes of old cells
/// since t0 as were handed out since t0, and, of the bytes left to mark, the part `bytes` is of
/// the bytes left until the band is used up. So the marking ends inside the band.
///
/// Start and pace read the heap's own counters (`born`, `old_bytes`) and the external reading,
/// none of them sampled. Only the `pacing` arm reads the sampled debt, which lags the births by
/// less than one batch (`allocation_pacing::PUBLISH_BYTES`, 1 MiB) when the arm is asked: that
/// arm may ask for a cycle that much later, the end stays at `grow_limit`.
#[inline(never)]
pub(super) fn slice(h: &mut Heap, bytes: usize) {
    h.cm.handed += bytes;
    if h.cm.late != 0 {
        return;
    }
    let to_mark = h.cm.t0_old_bytes.saturating_sub(h.cm.scanned);
    let left = h.cm.grow_limit.saturating_sub(crate::gc::cmark_old_bytes());
    let share = to_mark as u128 * bytes as u128 / (left as u128 + bytes as u128).max(1);
    let owed = h.cm.handed.saturating_sub(h.cm.scanned).max(share as usize) / 8;
    if owed == 0 {
        return;
    }
    let start = h.cm.log.then(std::time::Instant::now);
    if step(&mut h.cm, owed) {
        try_finish(h);
    }
    if let Some(start) = start {
        h.cm.slice_max_us = h.cm.slice_max_us.max(start.elapsed().as_micros() as u64);
    }
}

/// External bytes were born (a `Buffer`'s store, a `Map`'s table). They count
/// into the reading that asks for the old reclaim and the page heap hands out
/// none of them, so without this a program that grows by them alone never gets
/// a slice: the cycle stays open for a whole band of garbage and is then marked
/// in the pause. Over an unswept heap they pay for the sweep instead.
pub fn external_born(bytes: usize) {
    if !BUILT {
        return;
    }
    let h = heap();
    h.cm.ext_born = h.cm.ext_born.saturating_add(bytes);
    if h.sweeping() {
        super::sweep::owe(h, bytes);
    }
    if h.cm.phase == Phase::Marking && h.mode == Mode::Idle {
        slice(h, bytes);
    }
}

/// The marker run to completion (a synchronous full: `gc()`, out of memory).
/// `why`: who could not wait, for the log.
pub fn run_to_end(why: u32) {
    let h = heap();
    match h.cm.phase {
        Phase::Marking => {
            let (cells, bytes) = (h.cm.cells, h.cm.scanned);
            let start = std::time::Instant::now();
            loop {
                step(&mut h.cm, usize::MAX);
                if try_finish(h) {
                    break;
                }
            }
            if h.cm.log {
                eprintln!(
                    "[cmark-sync] cycle={} trigger={why} cells={} bytes={} before={bytes} handed={} us={}",
                    h.cm.cycles + 1,
                    h.cm.cells - cells,
                    h.cm.scanned - bytes,
                    h.cm.handed,
                    start.elapsed().as_micros()
                );
            }
        }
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
    // A cycle starts on a swept heap: until then a request waits for the next one.
    if !h.cm.on || h.cm.phase != Phase::Idle || h.sweeping() {
        return false;
    }
    h.cm.phase = Phase::Starting;
    true
}

/// Is the word `sab` (a `SAB_*` bit) on? For the places outside the heap.
pub fn sabotaged(sab: u32) -> bool {
    BUILT && heap().cm.sab & sab != 0
}

/// Bytes handed out on this thread so far, heap and external.
fn handed_out(h: &Heap) -> usize {
    super::born_bytes().0.saturating_add(h.cm.ext_born)
}

/// A full is over: the old and the external bytes born since the snapshot its
/// baseline is of. An exact full has no program beside it: none.
pub fn take_growth() -> (usize, usize) {
    if !BUILT {
        return (0, 0);
    }
    let h = heap();
    let mut growth = h.cm.growth.take();
    if h.cm.sab & SAB_NOGROWTH != 0 {
        growth = growth.map(|_| (0, 0));
    }
    h.cm.out_base = if growth.is_some() {
        h.cm.out_t0
    } else {
        handed_out(h)
    };
    growth.unwrap_or((0, 0))
}

/// What the reading grows by while the marker scans the old bytes, one per byte
/// handed out: it has grown by `grown` since the baseline, while `out` bytes were
/// handed out, so by `old * grown / out`.
fn meanwhile(h: &Heap, grown: usize) -> usize {
    let out = handed_out(h).saturating_sub(h.cm.out_base).max(1);
    (h.old_bytes as u128 * grown as u128 / out as u128) as usize
}

/// R-CYCLE-BAND: one band from the baseline to the END of a cycle. Start when
/// [`meanwhile`] takes what is left of the band. A young collection that promotes
/// many bytes can jump over that point, even over the end of the band: the
/// cycle then has `meanwhile` from its t0 (`grow_limit`). With nothing left, the
/// first slice after t0 would mark the whole heap in one stop.
pub fn start_due(grown: usize, band: usize) -> bool {
    if !on() || grown == 0 {
        return false;
    }
    let h = heap();
    if h.cm.phase != Phase::Idle || h.sweeping() {
        return false;
    }
    grown.saturating_add(meanwhile(h, grown)) >= band
}

/// The band since the last baseline is used up.
pub fn outgrown() -> bool {
    crate::gc::cmark_old_bytes() >= heap().cm.grow_limit
}
/// A cycle is open and owes the reclaim of the old bytes, unless they outgrew it.
/// Once marking has terminated the reclaim runs when it is asked for: it is the
/// cycle's end.
pub fn is_the_old_reclaim() -> bool {
    BUILT
        && match heap().cm.phase {
            Phase::Idle => false,
            Phase::Starting => true,
            Phase::Marking => !outgrown(),
            Phase::Done => false,
        }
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
        && !h.sweeping()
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
    // As a full does before its roots (`GcCycleState::new_full`): what the cache
    // holds at t0 would live to the end of this cycle, and the program has
    // cached the next closure by the start of the one after.
    if h.cm.sab & SAB_NOFORGET == 0 {
        crate::closure::forget_captured_singletons();
    }
    h.cm.spans.clear();
    h.cm.spans.extend(h.regions.iter().map(|s| (s.base, s.n)));
    copy_malloc_registry(&mut h.cm);
    note_ids(&mut h.cm);
    h.cm.malloc_cells = 0;
    h.cm.stack.clear();
    h.cm.scanned_cells.clear();
    h.cm.weak.clear();
    (h.cm.live_bytes, h.cm.live_large, h.cm.end_cells) = (0, 0, 0);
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
    (
        h.cm.closing_pushed,
        h.cm.closing_cells,
        h.cm.closing_refused,
        h.cm.row_roots,
    ) = (0, 0, 0, 0);
    h.cm.root_bit = OW_LATE;
    drop(h.cm.inbox.take());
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
    crate::gc::note_handle_ids(false);
    h.cm.pushed_at_start = h.cm.stack.len() as u64;
    h.cm.late_left = h.cm.late;
    h.cm.phase = Phase::Marking;
    h.cm.t0_old_bytes = h.old_bytes;
    let (limit, grown) = (crate::gc::cmark_growth_limit(), crate::gc::cmark_grown());
    h.cm.grow_limit = limit.max(crate::gc::cmark_old_bytes().saturating_add(meanwhile(h, grown)));
    h.cm.old_born = 0;
    h.cm.ext_t0 = crate::gc::cmark_external_bytes();
    h.cm.out_t0 = handed_out(h);
    h.cm.slice_max_us = 0;
    if h.cm.check == 3 {
        t0_copy(h);
    }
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
    if h.cm.closing && h.cm.owed & (if root { h.cm.root_bit } else { OW_YOUNG }) == 0 {
        h.cm.closing_refused += 1;
        return;
    }
    // The cell being traced has `fmark` already: this collection promoted it.
    if !root && h.cm.sab & SAB_NOPROMOSLOTS != 0 && h.cm.ctx.2 != 0 && has_fmark(&h.cm, h.cm.ctx.2)
    {
        return;
    }
    if let Some(t) = target(&h.cm, header, true) {
        if shade(&mut h.cm, t) && h.cm.closing && root && h.cm.check >= 2 {
            closing_stack_report(h, header);
        }
    }
}

/// A SHAPE ROW IS FOLLOWED ONLY FROM A LIVE CELL: the row's words (keys list,
/// prototype, evaluation holder) are edges of the cell that names the row, as
/// in the exact full (`gc::layout_slot_visit`), and the row gets the carrier
/// notes that trace gives it, which the prunes after the cycle read.
///
/// # Safety
/// `header` is an allocated cell of this heap.
unsafe fn follow_row(cm: &mut Cm, header: usize) {
    let ty = type_of(header);
    if cm.sab & SAB_NOROWS != 0
        || !(crate::gc_type_is_object!(ty) || ty == crate::gc::GC_TYPE_OBJECT_META)
        || (*(header as *const crate::gc::GcHeader)).gc_flags & crate::gc::GC_FLAG_FORWARDED != 0
    {
        return;
    }
    let notes = cm.sab & SAB_NONOTES == 0;
    crate::object::shapes::cmark_row_words(ty, header + HEADER, notes, &mut |w| visit_word(cm, w));
}

/// A young collection inside a cycle (its start included) scans `header`. A
/// cell it promotes is born marked and the marker never scans it. Its words
/// need nothing: each was reachable at t0, or logged when it was read from a
/// weak place, or names a cell born since. Two things are not words: the
/// shape row it names, and, for a weak holder, the slots only the end judges.
#[inline(never)]
pub(super) fn young_scanned(h: *mut Heap, header: usize) {
    let h = unsafe { &mut *h };
    if h.judge {
        let holder = unsafe { crate::weakref::is_weak_holder_header(header as *mut _) };
        if !holder && super::contains(header) && !super::pass::is_old(header as *mut u8) {
            h.cm.end_young_cells += 1;
        }
        return;
    }
    unsafe {
        follow_row(&mut h.cm, header);
        if crate::weakref::is_weak_holder_header(header as *mut _) {
            h.cm.weak.push(header);
        }
    }
}

/// A weak holder is born. An old birth is marked and never scanned.
#[inline]
pub fn weak_holder_born(user: usize) {
    if BUILT && heap().cm.live {
        heap().cm.weak.push(user - HEADER);
    }
}
pub fn marking() -> bool {
    BUILT && matches!(heap().cm.phase, Phase::Marking | Phase::Done)
}

/// A young collection is asked for: is it the cycle's end instead? Only under
/// the late marker, at the n-th request. A cycle whose marking has terminated
/// asks for its end itself (`gc::policy::due_trigger`) and leaves the young
/// request alone.
pub fn end_due() -> bool {
    let h = heap();
    if h.cm.closing {
        return false;
    }
    match h.cm.phase {
        Phase::Marking | Phase::Done if h.cm.late != 0 => {
            h.cm.late_left = h.cm.late_left.saturating_sub(1);
            h.cm.late_left == 0
        }
        _ => false,
    }
}

/// A weak slot (a WeakRef or WeakMap entry, a FinalizationRegistry token, a
/// hidden atom, a native id's object) is about to hand the program `bits` as
/// a strong value. True while the marker owns the log: the caller logs the
/// value, because the snapshot holds no edge to it and it may be white.
#[inline]
pub fn weak_read(bits: u64) -> bool {
    BUILT && {
        let h = heap();
        let marking = matches!(h.cm.phase, Phase::Marking | Phase::Done);
        if marking && h.cm.check == 3 {
            let a = word_addr(bits);
            if a & 7 == 0
                && a >= PAGE
                && h.cm
                    .t0_cells
                    .binary_search_by_key(&(a - HEADER), |c| c.0)
                    .is_ok()
                && !has_fmark(&h.cm, a - HEADER)
            {
                h.cm.t0_weak.push(a - HEADER);
            }
        }
        marking && h.cm.sab & SAB_NOWEAKLOG == 0
    }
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
    take_log(&mut h.cm);
    h.cm.closing_pushed = h.cm.stack.len() as u64;
    let before = h.cm.cells;
    let scanned_before = h.cm.scanned_cells.len();
    while !(h.cm.stack.is_empty() && h.cm.cur == h.cm.cur_end && h.cm.inbox.is_empty()) {
        step(&mut h.cm, usize::MAX);
        if h.cm.sab & SAB_EARLYEND == 0 {
            crate::gc::cmark_log_flush();
        }
        take_log(&mut h.cm);
    }
    h.cm.closing_cells = h.cm.cells - before;
    if h.cm.check == 3 {
        closing_holders_report(h, scanned_before);
    }
    h.cm.closing_cells_max = h.cm.closing_cells_max.max(h.cm.closing_cells);
}
/// `PHEAP_CMARK_CHECK=3`: WHO HELD, AT T0, THE CELLS THE CLOSING STEP SCANS.
/// They were white when marking terminated. If the snapshot argument holds,
/// nothing the marker is owed named them at t0: no cell it scanned, no young
/// survivor, no cell born marked in the starting collection, no word the
/// starting stack scan read, and no weak slot handed one out since. Then only
/// each other and dead cells held them (an island a stale stack word names).
/// Any other holder is an edge the start missed. A count over one run.
#[inline(never)]
fn closing_holders_report(h: &mut Heap, scanned_before: usize) {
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
                let Some(i) = named(cm.t0_words[at + k]) else {
                    continue;
                };
                held[i] |= class;
                edges[class.trailing_zeros() as usize] += 1;
                if class & (SCANNED | YOUNG | PROMOTED) != 0 && first.len() < 6 {
                    first.push(format!(
                        "holder {hd:#x}+{:#x} (class {class}, type {}, {len} words, fmark now={}, word now {:#x}) -> {:#x} (type {})",
                        HEADER + 8 * k,
                        type_of(hd),
                        has_fmark(cm, hd),
                        load_word(hd + HEADER + 8 * k),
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

/// The cycle cannot be closed (no young collection can run now): the full
/// collection that follows finds it incomplete and drops it.
pub fn abandon() {
    let h = heap();
    if h.cm.phase == Phase::Done {
        h.cm.phase = Phase::Marking;
    }
}

/// `PHEAP_YOUNG_LOG`, at the end of a young collection: what the young-size
/// rule reads, what the heap holds, and per small class `bytes:pages:marked`.
#[inline(never)]
pub(super) fn young_log_line(h: &Heap) {
    let mut per = [(0u32, 0u32); SMALL_CLASSES];
    let (mut small, mut large_pages, mut free) = (0usize, 0usize, 0usize);
    for s in h.regions.iter() {
        let r = Region(s.base);
        if s.n != 1 {
            large_pages += s.n * PAGES;
            continue;
        }
        let mut p = 1;
        while p < PAGES {
            match r.kind(p) {
                K_SMALL => {
                    let pg = Page(r.page_addr(p));
                    let g = pg.geom();
                    let class = unsafe { *((pg.0 + 2) as *const u8) } as usize;
                    small += 1;
                    if class < SMALL_CLASSES {
                        per[class].0 += 1;
                        for w in 0..g.bw as usize {
                            per[class].1 += row(pg, g, 0, w).load(Relaxed).count_ones();
                        }
                    }
                }
                K_LHEAD => {
                    let n = run_pages(r.page_addr(p)).min(PAGES);
                    large_pages += n;
                    p += n - 1;
                }
                K_LTAIL => large_pages += 1,
                _ => free += 1,
            }
            p += 1;
        }
    }
    let classes: Vec<String> = per
        .iter()
        .enumerate()
        .filter(|x| x.1.0 != 0)
        .map(|(c, x)| format!("{}:{}:{}", GEOM[c].words as usize * 8, x.0, x.1))
        .collect();
    eprintln!(
        "[pheap-young] n={} allocated={} live_cells={} live_bytes={} reads={:?} promoted={} old_bytes={} committed={} regions={} small_pages={small} large_pages={large_pages} free_pages={free} pool_pages={} passed={} freed={} large_new={} classes={}",
        h.youngs,
        h.outcome.allocated_bytes,
        h.outcome.new_live_cells,
        h.outcome.new_live_bytes,
        h.young_reads,
        h.outcome.promoted_bytes,
        h.old_bytes,
        h.committed,
        h.regions.len(),
        h.outcome.pool_pages,
        h.outcome.pages_passed,
        h.outcome.pages_freed,
        h.outcome.large_new_bytes,
        classes.join(",")
    );
}

/// BORN MARKED: a cell that becomes old while `fmark` is in use (old birth,
/// promotion) is exempt from the cycle.
#[inline]
pub(super) fn born_small(h: &mut Heap, pg: Page, i: usize) {
    if h.cm.live && h.cm.sab & SAB_NOBORNMARK == 0 {
        pg.fmark(i >> 6).fetch_or(1u64 << (i & 63), Relaxed);
        h.cm.live_bytes += pg.cell_words() * 8;
        h.cm.old_born += pg.cell_words() * 8;
    }
}
#[inline]
pub(super) fn born_large(h: &mut Heap, run: usize) {
    if h.cm.live && h.cm.sab & SAB_NOBORNMARK == 0 {
        h.cm.live_bytes += run_pages(run) * PAGE;
        h.cm.old_born += run_pages(run) * PAGE;
        h.cm.live_large += super::large_share(run_pages(run));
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
        crate::gc::note_handle_ids(false);
    }
    h.cm.ids = Vec::new();
    if matches!(h.cm.phase, Phase::Marking | Phase::Done) {
        crate::gc::cmark_log_open(false);
    }
    let complete = h.cm.phase == Phase::Done;
    h.cm.closing = false;
    h.cm.phase = Phase::Idle;
    h.cm.live = false;
    // The malloc marks go with the exact full's malloc sweep.
    forget_malloc(&mut h.cm);
    h.cm.stack.clear();
    drop(h.cm.inbox.take());
    (h.cm.cur, h.cm.cur_end) = (0, 0);
    if !complete {
        h.cm.abandoned += 1;
        // The marker made carried notes, and nothing followed what they stand for.
        crate::object::shapes::clear_carried_notes_after_abort();
        clear_fmark(h);
        (h.cm.t0_cells, h.cm.t0_words, h.cm.t0_young, h.cm.t0_stack) =
            (Vec::new(), Vec::new(), Vec::new(), (0, Vec::new()));
        (h.cm.t0_promoted, h.cm.t0_weak) = (Vec::new(), Vec::new());
        return;
    }
    h.cm.cycles += 1;
    if h.cm.check == 3 {
        t0_check(h);
        (h.cm.t0_cells, h.cm.t0_words, h.cm.t0_young, h.cm.t0_stack) =
            (Vec::new(), Vec::new(), Vec::new(), (0, Vec::new()));
        (h.cm.t0_promoted, h.cm.t0_weak) = (Vec::new(), Vec::new());
    }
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
            if slot == "no-plain-word" && type_of(parent) == crate::gc::GC_TYPE_OBJECT {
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
    eprintln!(
        "[cmark-c2] cycle={} row_roots={} closing_refused={} owed={}",
        h.cm.cycles, h.cm.row_roots, h.cm.closing_refused, h.cm.owed
    );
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

/// The cycle is complete and ends by the marker's own row ([`begin_end`]), not
/// by an exact trace.
pub fn ends_by_row() -> bool {
    BUILT && {
        let h = heap();
        h.cm.phase == Phase::Done && !h.cm.exact()
    }
}

/// The remembered parent `parent` outlives the cycle that ends. The malloc
/// sweep ran before: it took its dead parents off the list
/// (`gc::pheap_cycle::unlist_dead_malloc_parents`) and cleared the marks of the
/// live ones, so a malloc parent that is still listed is alive.
pub(super) fn kept_at_end(parent: *mut u8) -> bool {
    !super::contains(parent as usize) || in_row(parent as usize)
}

/// Whoever asks for a full wants the dead young cells too, and the end of an
/// open cycle takes none: a young collection runs first.
pub fn owes_young_before_end() -> bool {
    let h = heap();
    matches!(h.cm.phase, Phase::Marking | Phase::Done)
        && !h.cm.closing
        && h.cm.late == 0
        && !h.cm.exact()
}

/// `fmark` of an old cell of this heap, also of one born after t0 (`target`
/// knows the mappings of t0 only).
fn in_row(header: usize) -> bool {
    if header & (PAGE - 1) == LARGE_HDR {
        return lstate(header - LARGE_HDR).load(Relaxed) & L_FMARK != 0;
    }
    let pg = Page::of(header);
    let i = pg.slot_of(header);
    pg.fmark(i >> 6).load(Relaxed) & (1u64 << (i & 63)) != 0
}

/// The thread's heap is gone: an open cycle is discarded, its log closed.
pub(super) fn thread_exit(h: &mut Heap) {
    if h.cm.starting {
        STARTING.fetch_sub(1, Relaxed);
    }
    if matches!(h.cm.phase, Phase::Marking | Phase::Done) {
        crate::gc::cmark_log_open(false);
    }
    h.cm = Cm::NEW;
}

/// THE END OF A CYCLE (R-END-OLD-ONLY). `begin_full`'s place is taken: no mark
/// is cleared. The collection marks in the marker's row, so its trace stops at
/// every old cell the marker has, and at every young cell: a young cell is live
/// here and its own collection judges it. None has to be scanned to judge an
/// old one. Young at t0: the starting collection scanned it and gave its old
/// words to the marker. Born later: each of its words was reachable at t0, or
/// logged when it was read from a weak place, or names a cell born since.
/// What is scanned is the roots and the stack, the weak holders, and any old
/// cell one of these names that the marker does not have. The remembered list
/// stays: it is the next young collection's. Returns the weak holders.
pub fn begin_end() -> Vec<usize> {
    let h = heap();
    assert!(h.mode == Mode::Idle && ends_by_row());
    lap("begin");
    super::note_peak();
    super::alloc::retire_all();
    // A young cell no collection has scanned may carry the layout of a spread copy.
    if heap().cm.sab & SAB_NOCOPIES == 0
        && let Some(note) = crate::object_value_doors::object_door!(
            NOTE_COPIES,
            crate::object::spread::note_copies_at_cycle_end
        )
    {
        note();
    }
    let h = heap();
    // The log is finished: every reference the program dropped since the
    // marker's stack ran empty.
    crate::gc::cmark_log_flush();
    let before = h.cm.cells;
    while !(h.cm.stack.is_empty() && h.cm.cur == h.cm.cur_end && h.cm.inbox.is_empty()) {
        step(&mut h.cm, usize::MAX);
    }
    h.cm.closing_cells = h.cm.cells - before;
    crate::gc::cmark_log_open(false);
    h.cm.phase = Phase::Idle;
    h.cm.end_cells = 0;
    let mut seeds = std::mem::take(&mut h.cm.weak);
    // A holder noted at its birth or by a young trace may be noted twice, or
    // have died young; its slot may even be another cell's. A young holder is
    // judged too: its dead old target is swept before its own collection.
    seeds.sort_unstable();
    seeds.dedup();
    let young = h.cm.sab & SAB_NOYOUNGHOLDERS == 0;
    seeds.retain(|&c| {
        super::is_cell_start(c)
            && (in_row(c) || young && !super::pass::is_old(c as *mut u8))
            && unsafe { crate::weakref::is_weak_holder_header(c as *mut _) }
    });
    let h = heap();
    h.cm.row_roots = seeds.len() as u64;
    h.cm.end_young_cells = 0;
    h.window_at_full = 0;
    h.mode = Mode::Full;
    h.judge = true;
    lap("log_and_seeds");
    seeds
}

/// The ending collection is over (`sweep::finish_end`).
pub(super) fn ended(h: &mut Heap) {
    h.cm.live = false;
    let external = crate::gc::cmark_external_bytes().saturating_sub(h.cm.ext_t0);
    h.cm.growth = Some((h.cm.old_born, external));
    let malloc_rows = h.cm.malloc.len();
    forget_malloc(&mut h.cm);
    h.cm.cycles += 1;
    if h.cm.log {
        eprintln!(
            "[cmark-end] cycle={} live_bytes={} malloc_rows={malloc_rows} malloc_cells={} marker_cells={} logged={} log_cells={} weak_holders={} end_cells={} end_young_cells={} regions={} handed={} slice_max_us={}",
            h.cm.cycles,
            h.cm.live_bytes,
            h.cm.malloc_cells,
            h.cm.cells,
            h.cm.logged,
            h.cm.closing_cells,
            h.cm.row_roots,
            h.cm.end_cells,
            h.cm.end_young_cells,
            h.regions.len(),
            h.cm.handed,
            h.cm.slice_max_us
        );
    }
}

#[cfg(test)]
pub fn end_by_row_in_tests() {
    heap().cm.end_in_tests = true;
}
/// Unit tests: the words, set directly. A word `PHEAP_SABOTAGE` names stays on.
#[cfg(test)]
pub fn configure(on: bool, check: u8, sab: u32) {
    let h = heap();
    h.read_env();
    h.cm.sab = 0;
    h.cm.read_env();
    (h.cm.on, h.cm.check, h.cm.sab) = (on, check, h.cm.sab | sab);
    h.cm.end_in_tests = false;
}
/// Unit tests: the young cells the last end scanned, weak holders aside.
#[cfg(test)]
pub fn end_young_cells() -> u64 {
    heap().cm.end_young_cells
}
/// Unit tests: the logged words that wait for the marker.
#[cfg(test)]
pub fn queued_log_words() -> usize {
    heap().cm.inbox.words.load(Relaxed)
}
/// Unit tests: the closing step may feed the marker every root word.
#[cfg(test)]
pub fn owe_all_in_tests() {
    heap().cm.owed = OW_ALL;
}
/// Unit tests: the old bytes grew by the whole band.
#[cfg(test)]
pub fn test_outgrow() {
    heap().cm.grow_limit = 0;
}
/// Unit tests: the stress schedule (`super::stress_full_due`) wants every collection
/// from here on to be a full until one is over.
#[cfg(test)]
pub fn test_stress_full_now(on: bool) {
    let h = heap();
    h.stress_every_alloc = on;
    let every = super::STRESS_FULL_EVERY;
    h.youngs += (every - 1).wrapping_sub(h.youngs + h.fulls) % every;
}
#[cfg(test)]
pub fn step_words(k: usize) -> bool {
    let h = heap();
    assert!(h.mode == Mode::Idle);
    h.cm.phase == Phase::Marking && step(&mut h.cm, k)
}
#[cfg(test)]
pub fn t0_violations() -> u64 {
    heap().cm.t0_violations
}
#[cfg(test)]
pub fn stats() -> (u64, u64, u64) {
    let h = heap();
    (h.cm.cycles, h.cm.marked, h.cm.floating)
}

const _: () = assert!(Mode::Idle as u8 != Mode::Young as u8);
