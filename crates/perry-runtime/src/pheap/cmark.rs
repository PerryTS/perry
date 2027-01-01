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
//! t0 are copied (`Cm::malloc`), and the mark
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
/// every hook below is dead code. The run-time word is `PHEAP_CMARK` (0: off).
///
/// Not on wasm32. The marker reads a cell by its eight-byte words and takes the low
/// 48 bits of each for one address ([`word_addr`]); there such a word can hold two
/// machine pointers, and the cell the second one names would be missed. The points
/// are not the reason: a start and an end are collections, which run at compiled
/// points (`scan::compiled_points_only`), and a slice reads no stack.
pub const BUILT: bool = cfg!(not(target_arch = "wasm32"));

/// A value word's address part (the tag bits are dropped without a decode,
/// as `gc::pheap_cycle::young_after` does).
const ADDRESS_BITS: u64 = 0x0000_FFFF_FFFF_FFFF;
/// An entry of the marker's stack is a header address, and above it the words of a
/// small page cell: the push has the page's geometry in hand, the pop would look the
/// page up again. 0: the length is found from the header ([`extent`]). Bit 0: [`slots::KEYS`].
const LEN_SHIFT: u32 = 48;
fn pushed_header(entry: u64) -> usize {
    (entry & ADDRESS_BITS & !7) as usize
}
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

mod check;
mod ids;
mod lap;
mod plain;
mod slots;
mod stack;
mod words;
mod young_rows;
pub use check::{check_after_trace, check_rows_after_prune};
use check::{
    closing_holders_report, judge_pairs, judge_stack_ids, owe_stack_report, t0_cell, t0_check,
    t0_copy, write_owed_reports,
};
use ids::push_id;
pub use ids::{
    IdPace, id_born, id_room, ids_answered, ids_asked, judged_edges_of, keeps_malloc_edge, note_id,
    take_ids,
};
pub use lap::lap;
pub(crate) use slots::CellSink;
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
    if !BUILT {
        return 0;
    }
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
    BUILT && (h.cm.checking || (h.cm.starting && h.cm.sab & SAB_NOPROMOSLOTS != 0))
}
pub fn ctx_phase(name: &'static str) {
    let h = heap();
    h.cm.ctx = (name, "", 0);
    h.cm.root_bit = phase_bit(name);
}
/// `named` gives the marker a cell that a word names only by chance, or only as a stack
/// word may: read with the receiver offset added. In the closing step the marker is owed
/// it wherever the word lies, as it is owed the cells of the stack (`OW_STACK`): the end
/// reads the word the same way and keeps the cell.
pub(crate) fn as_a_stack_word<R>(named: impl FnOnce() -> R) -> R {
    if !BUILT || !heap().cm.closing {
        return named();
    }
    let phase = std::mem::replace(&mut heap().cm.root_bit, OW_STACK);
    let result = named();
    heap().cm.root_bit = phase;
    result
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
    if !BUILT {
        return;
    }
    if h.cm.check >= 2 && h.cm.old_unmarked.binary_search(&header).is_ok() {
        let (phase, scanner, parent) = h.cm.ctx;
        h.cm.reach.push((header, parent, phase, scanner));
    }
}

pub(crate) struct Cm {
    /// `PHEAP_CMARK`, `PHEAP_CMARK_CHECK` (1: fatal, 2: report and go on, 3: 2 and the t0 copy),
    /// `PHEAP_FULL_EVERY`, `PHEAP_CMARK_LOG`, the sabotage words.
    pub on: bool,
    pub check: u8,
    pub full_every: usize,
    pub log: bool,
    /// `PHEAP_YOUNG_LOG`: one line per young collection (the young-size rule's inputs, pages per class).
    pub young_log: bool,
    pub sab: u32,
    /// The words of [`WORDS2`].
    pub sab2: u32,
    /// Slices run in this cycle.
    pub slices: u64,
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
    /// R-START-KEEPS: that collection makes every cell it reaches old
    /// (`pass::age_window`).
    pub keeps: bool,
    /// `Heap::births_in_gc` when that collection began.
    births_before: u64,
    /// Bytes promoted by young collections since the growth past the baseline
    /// began (`out_base`).
    pub promoted: usize,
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
    stack: stack::MarkStack,
    /// The partly scanned cell: next word and end. Equal: none.
    cur: usize,
    cur_end: usize,
    /// The reservation's descriptors as this thread's heap reads them.
    probe: crate::arena::PagedProbe,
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
    /// R-RECORD-EDGES: `(id, word)`, what the records only a JS value owns named
    /// at t0, by id once the start is over; the record whose edges a root scanner
    /// reports now (0: none).
    id_edges: Vec<(u64, u64)>,
    id_edges_open: bool,
    edge_owner: u64,
    /// R-ID-ROOM: a handle registry waits for the end of this cycle.
    id_pace: Option<IdPace>,
    /// Bytes of old cells scanned and bytes handed out since t0, and the bytes
    /// that may be handed out until everything is scanned ([`slice`]).
    pub scanned: usize,
    pub handed: usize,
    pub room: usize,
    /// [`slice`] does nothing before so many bytes were handed out (R-SLICE-PAGE).
    next_slice: usize,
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
    /// At t0: the bytes of the page heap that were old before.
    t0_old_bytes: usize,
    /// `PHEAP_CMARK_LOG`: the longest slice of the cycle.
    slice_max_us: u64,
    /// `PHEAP_CMARK_CHECK`, between `close` and the comparison: the old cells
    /// that had no `fmark` when marking ended, by address.
    old_unmarked: Vec<usize>,
    /// Those of them only the end's own stack scan leads to ([`judge_stack_ids`]).
    stack_ids: Vec<usize>,
    /// The cells of `t0_malloc` that question alone marked: not the marker's.
    stack_malloc: Vec<usize>,
    pub checking: bool,
    /// Check mode: where the exact trace is (root phase, scanner, the cell
    /// being scanned), how it first reached each cell of `old_unmarked`
    /// `(cell, parent, phase, scanner)`, and the cells the marker scanned.
    ctx: (&'static str, &'static str, usize),
    reach: Vec<(usize, usize, &'static str, &'static str)>,
    scanned_cells: Vec<usize>,
    /// Check mode, R-SLOTS: the slots of the cell the loop is in, by the exact trace
    /// (false: one that holds a number), the marks set from a word that is no slot, and
    /// those from a number.
    decided: Vec<(usize, bool)>,
    pub stray: u64,
    pub lanes: u64,
    /// THE T0 COPY (`PHEAP_CMARK_CHECK=3` only; empty otherwise, and no part
    /// of the collector): every cell that was old at t0, by address, as
    /// `(header, first word in t0_words, words)`, and its slots: `(address, word)`.
    t0_cells: Vec<(usize, usize, usize)>,
    /// Check 3: the same of every malloc cell of t0.
    t0_malloc: Vec<(usize, usize, usize)>,
    t0_words: Vec<(usize, u64)>,
    /// Check 3: the young survivors of the starting collection, in the same form (their words are in `t0_words`).
    t0_young: Vec<(usize, usize, usize)>,
    /// Check 3: the machine stack at t0, `(lowest address, words)`, for the
    /// closing step's stack report; `stack_reports`: lines printed so far.
    t0_stack: (usize, Vec<u64>),
    stack_reports: u32,
    /// Check 3: the cells whose stack report is owed, with the step that pushed them. A
    /// store barrier can reach the push, and a barrier calls nothing that is not known:
    /// [`end_closing`] writes the reports.
    owed_reports: Vec<(usize, &'static str)>,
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
        sab2: 0,
        slices: 0,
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
        keeps: false,
        births_before: 0,
        promoted: 0,
        closing: false,
        closing_pushed: 0,
        closing_cells: 0,
        closing_cells_max: 0,
        live: false,
        stack: stack::MarkStack::new(),
        cur: 0,
        cur_end: 0,
        probe: crate::arena::PagedProbe::UNREAD,
        malloc: Vec::new(),
        malloc_sorted: false,
        malloc_range: NO_MALLOC,
        malloc_later: Vec::new(),
        malloc_cells: 0,
        ids: Vec::new(),
        ids_on: false,
        id_edges: Vec::new(),
        id_edges_open: false,
        edge_owner: 0,
        id_pace: None,
        scanned: 0,
        handed: 0,
        room: 1,
        next_slice: 0,
        ext_born: 0,
        ext_t0: 0,
        old_born: 0,
        out_t0: 0,
        out_base: 0,
        growth: None,
        t0_old_bytes: 0,
        slice_max_us: 0,
        old_unmarked: Vec::new(),
        stack_ids: Vec::new(),
        stack_malloc: Vec::new(),
        checking: false,
        ctx: ("", "", 0),
        reach: Vec::new(),
        scanned_cells: Vec::new(),
        decided: Vec::new(),
        stray: 0,
        lanes: 0,
        t0_cells: Vec::new(),
        t0_malloc: Vec::new(),
        t0_words: Vec::new(),
        t0_young: Vec::new(),
        t0_stack: (0, Vec::new()),
        stack_reports: 0,
        owed_reports: Vec::new(),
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

    /// `fmark` is in use: what becomes old gets it ([`born_small`]).
    #[inline(always)]
    pub fn marks_births(&self) -> bool {
        self.live && self.sab & SAB_NOBORNMARK == 0
    }

    pub fn read_env(&mut self) {
        let env_var = |n: &str| std::env::var(n).ok().filter(|v| !v.is_empty() && v != "0");
        self.young_log |= env_var("PHEAP_YOUNG_LOG").is_some();
        // On by default; `PHEAP_CMARK=0` leaves the full to one stop. Unit tests ask for
        // a cycle themselves ([`configure`]): most of them count fulls.
        self.on |= BUILT
            && match std::env::var("PHEAP_CMARK") {
                Ok(v) if !v.is_empty() => v != "0",
                _ => !cfg!(test),
            };
        if let Some(v) = env_var("PHEAP_CMARK_CHECK") {
            self.check = match v.as_str() {
                "2" => 2,
                "3" => 3,
                _ => 1,
            };
        }
        self.log |= env_var("PHEAP_CMARK_LOG").is_some();
        self.exact_end |= env_var("PHEAP_CMARK_END").is_some_and(|v| v == "exact");
        if let Some(n) = env_var("PHEAP_FULL_EVERY").and_then(|v| v.parse::<usize>().ok()) {
            self.full_every = n;
        }
        if let Ok(v) = std::env::var("PHEAP_SABOTAGE") {
            for n in v.split(',') {
                let word = WORDS.iter().find(|(word, _)| *word == n);
                self.sab |= word.map_or(0, |(_, bit)| *bit);
                let word = WORDS2.iter().find(|(word, _)| *word == n);
                self.sab2 |= word.map_or(0, |(_, bit)| *bit);
            }
        }
        if let Some(n) = env_var("PHEAP_CMARK_LATE").and_then(|v| v.parse::<usize>().ok()) {
            self.late = n;
        }
        if let Some(v) = env_var("PHEAP_CMARK_OWED") {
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

/// M2, first half: the cell slot `header` (a multiple of 8) names, by the
/// reservation's descriptor of its region, as in the exact trace, the region's
/// kind byte and the page's class byte. `strict`: only a cell start. What was
/// mapped since t0 holds young cells and cells born marked: none is pushed.
#[inline(always)]
fn target(cm: &Cm, header: usize, strict: bool) -> Option<Target> {
    let base = cm.probe.paged_base(header)?;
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
            // `header` is a multiple of 8, so the offset is one in words.
            let i = ((((off - hb) >> 3) as u64 * g.inv as u64) >> 32) as usize;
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
///
/// Most words name a cell that has it: that test comes first, and is a plain read.
#[inline(always)]
fn shade(cm: &mut Cm, t: Target) -> bool {
    let validate = cm.sab & SAB_NOVALIDATE == 0;
    shade_in(cm, t, validate)
}
#[inline(always)]
fn shade_in(cm: &mut Cm, t: Target, validate: bool) -> bool {
    match t {
        Target::Small(pg, g, i) => {
            let (w, b) = (i >> 6, 1u64 << (i & 63));
            if row(pg, g, 3, w).load(Relaxed) & b != 0 {
                return false;
            }
            if validate && row(pg, g, 0, w).load(Relaxed) & row(pg, g, 1, w).load(Relaxed) & b == 0
            {
                return false;
            }
            if row(pg, g, 3, w).fetch_or(b, Relaxed) & b != 0 {
                return false;
            }
            cm.live_bytes += g.words as usize * 8;
            let header = pg.0 + g.hdr_words as usize * 8 + i * g.words as usize * 8;
            cm.stack
                .push(header as u64 | ((g.words as u64) << LEN_SHIFT));
        }
        Target::Large(run) => {
            let s = lstate(run).load(Relaxed);
            if s & L_FMARK != 0 {
                return false;
            }
            if validate && (s & L_MARK == 0 || s & L_AGE == 0) {
                return false;
            }
            if lstate(run).fetch_or(L_FMARK, Relaxed) & L_FMARK != 0 {
                return false;
            }
            cm.live_bytes += run_pages(run) * PAGE;
            cm.live_large += super::large_share(run_pages(run));
            cm.stack.push((run + LARGE_HDR) as u64);
        }
    }
    true
}

/// A word read from a cell or taken from the log: followed only if it names
/// the start of an old cell (the reference form is `header + GC_HEADER_SIZE`).
#[inline(never)]
fn visit_word(cm: &mut Cm, word: u64) {
    visit_word_in::<false>(cm, word);
}
/// [`visit_word`] expanded in the word loop of any other slice (`SLICE`: R-LEAF).
#[inline(always)]
fn visit_word_in<const SLICE: bool>(cm: &mut Cm, word: u64) {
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
        if shade(cm, t) && SLICE {
            plain::drop_leaf(cm);
        }
    } else if header >= cm.malloc_range.0 && header <= cm.malloc_range.1 {
        visit_malloc(cm, header);
    }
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
            cm.stack.push(header as u64);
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
/// itself, with the start rule for its slots: it is reachable at t0.
///
/// The closing collection of the exact end gives an unmarked one to the marker by the
/// rule of a page cell ([`start_target`]): the word that names it is one the marker is
/// owed (the stack, whose words may be stale). What the cell names is read by the marker.
#[inline(never)]
pub fn start_malloc(header: *mut crate::gc::GcHeader) {
    let h = heap();
    if !h.cm.starting || h.cm.sab & SAB_NOMALLOC != 0 {
        return;
    }
    if !h.cm.closing {
        unsafe { crate::gc::mark_state::set_malloc_row(header) };
        return;
    }
    if h.cm.owed & h.cm.root_bit == 0 {
        h.cm.closing_refused += 1;
        return;
    }
    if h.cm.sab2 & S2_CLOSESTACKONLY != 0 {
        return;
    }
    let before = h.cm.malloc_cells;
    visit_malloc(&mut h.cm, header as usize);
    if h.cm.malloc_cells != before && h.cm.check >= 2 {
        owe_stack_report(&mut h.cm, header as usize);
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

/// M1: the end of the cell that starts at `header` (every address on the marker's
/// stack does), from the page (class table) or the run header cut to its mapping;
/// never from the object.
fn extent(cm: &mut Cm, header: usize) -> usize {
    let (end, over) = cell_end(cm, header);
    cm.over_cell += over as u64;
    end
}
/// `(end, the run header claimed more than its mapping)`.
#[inline(always)]
fn cell_end(cm: &Cm, header: usize) -> (usize, bool) {
    if cm.probe.paged_base(header).is_none() {
        // The marker's stack holds page cells and rows of the malloc registry.
        let size = unsafe { (*(header as *const crate::gc::GcHeader)).size as usize };
        return (header + (size & !7).max(HEADER), false);
    }
    if header & (PAGE - 1) != LARGE_HDR {
        return (header + Page::of(header).geom().words as usize * 8, false);
    }
    let run = header - LARGE_HDR;
    let (base, n) = crate::arena::paged_span(run).unwrap_or((run, 0));
    let (claimed, room) = (run_pages(run) * PAGE, base + n * REGION - run);
    (run + claimed.min(room), claimed > room)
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
/// Scan at most `budget` words. True when the stack is empty and no cell is
/// partly scanned (the caller then runs the termination test).
///
/// What cannot change while a slice runs is asked once: a provider, the check modes
/// and the sabotage words have a loop of their own.
pub(super) fn step(cm: &mut Cm, budget: usize) -> bool {
    if !BUILT {
        return true;
    }
    if !cm.malloc_sorted {
        sort_malloc(cm);
    }
    if plain::is_plain(cm) {
        plain::step_plain(cm, budget)
    } else {
        step_in(cm, budget)
    }
}
#[inline(never)]
fn step_in(cm: &mut Cm, mut budget: usize) -> bool {
    loop {
        if cm.cur == cm.cur_end {
            if !cm.inbox.is_empty() {
                take_log(cm);
            }
            if budget == 0 && !cm.stack.is_empty() {
                return false;
            }
            let Some(entry) = cm.stack.pop() else {
                return true;
            };
            let header = pushed_header(entry);
            budget = budget.saturating_sub(1);
            cm.scanned += HEADER;
            // The second run of a table is no cell of its own.
            if entry & slots::KEYS == 0 {
                if cm.check >= 2 {
                    cm.scanned_cells.push(header);
                }
                // The question of the loop that ships, so the check judges its answer.
                let words = (entry >> LEN_SHIFT) as usize;
                if unsafe { plain::row_due(plain::Rows::of(cm), header, words) }.0 {
                    unsafe { follow_row(cm, header) };
                }
                if !cm.exact() && unsafe { crate::weakref::is_weak_holder_header(header as *mut _) }
                {
                    cm.weak.push(header);
                    continue;
                }
                cm.cells += 1;
            }
            let cell = slots::open(cm, entry);
            (cm.cur, cm.cur_end) = (cell.cur, cell.end);
            cm.scanned += cell.rest;
            budget = budget.saturating_sub(cell.cost);
        }
        let words = ((cm.cur_end - cm.cur) / 8).min(budget);
        let (from, to) = (cm.cur, cm.cur + words * 8);
        cm.cur = to;
        cm.scanned += words * 8;
        budget -= words;
        let cells = cm.cells;
        if cm.check != 0 {
            check::same_lookup(cm, from, to);
            check::read_run(cm, from, to);
        } else {
            for at in (from..to).step_by(8) {
                let w = load_word(at);
                if may_name(w) || cm.ids_on {
                    visit_word_in::<true>(cm, w);
                }
            }
        }
        budget = budget.saturating_sub((cm.cells - cells) as usize);
        if cm.cur != cm.cur_end {
            return false;
        }
    }
}

/// Does no word of `header` name a cell, by its type (strings, numbers' stores)
/// or by the layout its header states, the exact trace's own test? A layout that
/// says so now and did not at t0 changed by stores and removals, and each logged
/// the word it took away. A forwarded cell names its successor. With a provider
/// registered the words of a layout without references are read, its handles are none
/// of them; not the bytes of a type without slots, which the exact trace never reads:
/// the length of a string or its text would name an id and keep that record.
///
/// So the answer holds at every point of a slice, whenever in the cycle it is asked:
/// where the cell is marked (R-LEAF, `plain`) as where it is taken off the stack.
#[inline(always)]
fn holds_no_reference(cm: &Cm, header: usize) -> bool {
    // SAFETY: a popped cell, as in `cell_end`.
    unsafe {
        let cell = &(*(header as *const crate::gc::GcHeader));
        !cm.ids_on && crate::gc::gc_object_yields_no_child_slots(cell)
            || cell.gc_flags & crate::gc::GC_FLAG_FORWARDED == 0
                && crate::gc::gc_type_info(cell.obj_type).is_some_and(|info| info.pointer_free)
    }
}

/// Can `word` name a cell? The test [`visit_word`] makes first, for the loop:
/// most words are numbers.
#[inline(always)]
fn may_name(word: u64) -> bool {
    let a = word_addr(word);
    a & 7 == 0 && a >= PAGE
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

/// THE PROGRAM-THREAD DRIVER: `bytes` were handed out, by a refill, a large
/// birth or outside the heap ([`external_born`]).
///
/// R-PACE-ROOM, the invariant: when it returns, the marker has scanned at least
/// the share of the old bytes of t0 that the bytes handed out since t0 are of
/// the cycle's room ([`cycle_room`]), or it is done. So all is marked by the time
/// the room is handed out, and that is the most a cycle adds to the heap. The
/// rate is fixed at t0: a slice follows from the births that asked for it, times
/// that rate, whatever was handed out before.
///
/// R-SLICE-PAGE: it is asked once per page handed out, the unit the heap hands memory
/// out in, and not once per run: in a page with gaps a run is a cell or two, and each
/// would pay for a slice's entry. The marker is behind by less than a page's share.
#[inline(always)]
pub(super) fn slice(h: &mut Heap, bytes: usize) {
    if !BUILT {
        return;
    }
    h.cm.handed += bytes;
    if h.cm.handed < h.cm.next_slice {
        return;
    }
    paced_slice(h);
}
#[inline(never)]
fn paced_slice(h: &mut Heap) {
    h.cm.slices += 1;
    if h.cm.sab2 & S2_RUNSLICES == 0 {
        h.cm.next_slice = h.cm.handed + PAGE;
    }
    if h.cm.late != 0 {
        return;
    }
    let to_scan = h.cm.t0_old_bytes.max(h.cm.room) as u128;
    let share = (h.cm.handed as u128 * to_scan / h.cm.room as u128) as usize;
    let owed = share.saturating_sub(h.cm.scanned).div_ceil(8);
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
    if !BUILT {
        return;
    }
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
            crate::gc::trigger_watermark::retire_trigger_watermark();
        }
        _ => {}
    }
}

/// A PARKED PROGRAM (R-IDLE-SLICES): no birth pays, so the caller asks for one
/// page of words at a time, what a refill pays for at most, and looks for a wake
/// in between. True while marking is not complete.
pub fn park_slice() -> bool {
    if !BUILT {
        return false;
    }
    let h = heap();
    if h.cm.phase != Phase::Marking || h.mode != Mode::Idle || h.cm.late != 0 {
        return false;
    }
    if step(&mut h.cm, PAGE / 8) {
        try_finish(h);
    }
    h.cm.phase == Phase::Marking
}

/// Ask for a cycle: the next young collection is its start. False when the
/// word is off or a cycle exists.
pub fn request_start() -> bool {
    if !BUILT {
        return false;
    }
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

/// [`sabotaged`] for the words of [`WORDS2`].
pub fn sabotaged2(bit: u32) -> bool {
    BUILT && heap().cm.sab2 & bit != 0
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
    // What was promoted since t0 is in the growth of the next cycle.
    h.cm.out_base = if growth.is_some() {
        h.cm.out_t0
    } else {
        h.cm.promoted = 0;
        handed_out(h)
    };
    growth.unwrap_or((0, 0))
}

/// The bytes the program may be handed while the marker scans `old` bytes: a
/// third of the band, and no more than `old` (the marker is never slower than the
/// births).
///
/// Why a third. A cell that dies during a cycle is garbage the cycle does not
/// see: it is still held when the next one starts, and counts as growth there.
/// So in a program whose births all count, three stretches of births share one
/// band: those of the last marking, those of the sweep after it, those of the
/// marking now. Each of them can be the longest, so each has the same room, and
/// the third ends where the band does. The sweep keeps to it too
/// (`sweep::finish_end`).
fn cycle_room(old: usize, band: usize) -> usize {
    old.min(band / 3).max(1)
}

/// The room of a cycle that starts at the end of the window that is open, `rise` more old
/// bytes until then.
pub(super) fn next_room(h: &Heap, rise: usize) -> usize {
    cycle_room(h.old_bytes.saturating_add(rise), crate::gc::cmark_band())
}

/// Bytes handed out since the snapshot the baseline is of.
fn out_since_base(h: &Heap) -> usize {
    handed_out(h).saturating_sub(h.cm.out_base).max(1)
}

/// What the reading grows by until a cycle started now is marked. Since the
/// baseline `grown` bytes entered it by births (old cells, external bytes), while
/// `out` bytes were handed out ([`out_since_base`]), so it is `room * grown / out`. Promoted bytes are
/// no part of it: they enter in a young collection, and the one that starts the
/// cycle has just emptied the window.
fn meanwhile(h: &Heap, grown: usize, out: usize) -> usize {
    (next_room(h, 0) as u128 * grown as u128 / out as u128) as usize
}

/// R-CYCLE-BAND: one band from the baseline to the END of a cycle. Start when
/// [`meanwhile`] takes what is left of the band. A young collection that promotes
/// many bytes can jump over that point, so the question is asked before it runs
/// (`gc::policy::promotions_make_start_due`). A cycle that is due still waits for
/// the sweep of the last one ([`request_start`]); the caller sees to that.
///
/// `expected`: the part of `grown` that the young collection about to run is yet to
/// promote. Without births into the reading the cycle starts where the full it
/// stands for would run, so there are as many cycles as fulls.
pub fn start_due(grown: usize, expected: usize, band: usize) -> bool {
    if !on() || grown == 0 {
        return false;
    }
    let h = heap();
    let promoted = if h.cm.sab & SAB_LEADALL != 0 {
        0
    } else {
        h.cm.promoted.saturating_add(expected)
    };
    let births = grown.saturating_sub(promoted);
    h.cm.phase == Phase::Idle
        && grown.saturating_add(meanwhile(h, births, out_since_base(h))) >= band
}

/// R-OLD-ROOM: `start_due(grown, 0, band)` has just said no. How many bytes may be born into
/// the reading before it can say yes?
///
/// By `x` such bytes `grown` rises by `x`, and [`meanwhile`] by at most `x * (births + R) / out`:
/// the room, never above R = band / 3, rises by at most `x`; `out` only rises. So the sum
/// rises by at most `x * (out + births + R) / out`, and one for the division. The answer is a
/// constant part of what is left, so the questions grow few: each one leaves less, down to a
/// birth.
pub fn start_room(grown: usize, band: usize) -> usize {
    let h = heap();
    let births = if h.cm.sab & SAB_LEADALL != 0 {
        grown
    } else {
        grown.saturating_sub(h.cm.promoted)
    };
    let out = out_since_base(h);
    let ahead = grown.saturating_add(meanwhile(h, births, out));
    let left = band.saturating_sub(ahead).saturating_sub(1);
    let out = out as u128;
    (left as u128 * out / (out + births as u128 + (band / 3) as u128)) as usize
}

/// A cycle is open and owes the reclaim of the old bytes, however far they grow:
/// its slices end it within its room (R-PACE-ROOM), and finishing it at once would
/// put the rest of the heap into one stop. Once marking has terminated the reclaim runs when it is asked for: it is the
/// cycle's end.
pub fn is_the_old_reclaim() -> bool {
    BUILT
        && match heap().cm.phase {
            Phase::Idle => false,
            Phase::Starting => true,
            Phase::Marking => true,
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
    if !BUILT {
        return Phase::Idle;
    }
    heap().cm.phase
}

/// `begin_young`, after the runs are closed.
pub(super) fn at_begin_young(h: &mut Heap) {
    if !BUILT {
        return;
    }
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
    h.cm.probe = crate::arena::PagedProbe::read();
    copy_malloc_registry(&mut h.cm);
    ids::at_start(&mut h.cm);
    h.cm.malloc_cells = 0;
    h.cm.stack = stack::MarkStack::new();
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
    (h.cm.next_slice, h.cm.slices) = (0, 0);
    h.cm.root_bit = OW_LATE;
    drop(h.cm.inbox.take());
    h.cm.starting = true;
    h.cm.live = true;
    STARTING.fetch_add(1, Relaxed);
    // Counted for this collection: what it does not mark by the word.
    h.cm.old_born = 0;
    h.cm.keeps = h.cm.sab & SAB_STARTAGES == 0;
    h.cm.births_before = h.births_in_gc;
    if h.cm.keeps {
        super::pass::age_window(h);
    }
}

/// R-START-NO-REPAIR: can a cell stay young after the young collection that is running?
/// Not after one that keeps what it reaches: every cell born before it has the age of a
/// survivor (`pass::age_window`). Only one born while it runs stays young. So until there
/// is one, no cell it makes old is owed a place on the remembered list, and no slot has
/// to be asked for it.
#[inline(always)]
pub fn some_stay_young() -> bool {
    if !BUILT {
        return true;
    }
    let h = heap();
    !h.cm.keeps || h.births_in_gc != h.cm.births_before
}

/// `finish_young`: t0. The program resumes with the log open.
pub(super) fn at_finish_young(h: &mut Heap) {
    if !BUILT {
        return;
    }
    if !h.cm.starting {
        return;
    }
    h.cm.starting = false;
    STARTING.fetch_sub(1, Relaxed);
    if h.cm.closing {
        return;
    }
    crate::gc::note_handle_ids(false);
    ids::open_edges(&mut h.cm);
    h.cm.pushed_at_start = h.cm.stack.len() as u64;
    h.cm.late_left = h.cm.late;
    h.cm.phase = Phase::Marking;
    if h.cm.keeps && h.cm.marks_births() {
        // Every byte that became old; large and old births have been counted.
        h.cm.live_bytes += h.outcome.promoted_bytes.saturating_sub(h.cm.old_born);
    }
    h.cm.keeps = false;
    // What the marker has to scan: the cells this collection made old are marked.
    h.cm.t0_old_bytes = h.old_bytes - h.outcome.promoted_bytes.min(h.old_bytes);
    h.cm.room = cycle_room(h.cm.t0_old_bytes, crate::gc::cmark_band());
    if h.cm.sab & SAB_FULLROOM != 0 {
        h.cm.room = h.cm.t0_old_bytes.max(1);
    }
    (h.cm.old_born, h.cm.promoted) = (0, 0);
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
    if !BUILT {
        return;
    }
    let h = heap();
    if h.cm.edge_owner != 0 {
        ids::keep_edge(&mut h.cm, (header + HEADER) as u64);
        return;
    }
    if h.cm.starting
        && let Some(t) = target(&h.cm, header, true)
    {
        start_target(h, t, header, root);
    }
}
/// [`start_edge`] for a slot whose cell the edge step has looked up.
#[inline(never)]
pub(super) fn start_slot(start: super::pass::Start, header: usize) {
    if !BUILT {
        return;
    }
    use super::pass::Start;
    let t = match start {
        Start::Small { pg, slot, .. } => Target::Small(pg, pg.geom(), slot),
        Start::Large(run) => Target::Large(run),
    };
    start_target(heap(), t, header, false);
}
#[inline(always)]
fn start_target(h: &mut Heap, t: Target, header: usize, root: bool) {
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
    if shade(&mut h.cm, t) && h.cm.closing && root && h.cm.check >= 2 {
        owe_stack_report(&mut h.cm, header);
    }
}

/// A SHAPE ROW IS FOLLOWED ONLY FROM A LIVE CELL: the row's words (keys list,
/// prototype, evaluation holder) are edges of the cell that names the row, as
/// in the exact full (`gc::layout_slot_visit`), and the row gets the carrier
/// notes that trace gives it, which the prunes after the cycle read.
///
/// # Safety
/// `header` is an allocated cell of this heap.
pub(super) unsafe fn follow_row(cm: &mut Cm, header: usize) {
    if !BUILT {
        return;
    }
    let ty = type_of(header);
    if cm.sab & SAB_NOROWS != 0
        || !(crate::gc_type_is_object!(ty)
            || ty == crate::gc::GC_TYPE_OBJECT_META
            || ty == crate::gc::GC_TYPE_CLOSURE && cm.sab2 & S2_FNROWS == 0)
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
///
/// R-ROW-ONCE, asked in line as the marker's own loop asks it (`plain`): most objects
/// name a row that has been given and has its notes, and are no weak holder.
///
/// # Safety
/// `header` is an allocated cell this collection has reached.
#[inline(always)]
pub(super) unsafe fn young_scanned(h: *mut Heap, header: usize) {
    if !BUILT {
        return;
    }
    let cell = &*(header as *const crate::gc::GcHeader);
    if !(*h).judge
        && crate::gc_type_is_object!(cell.obj_type)
        && cell.gc_flags & crate::gc::GC_FLAG_FORWARDED == 0
        && crate::object::shapes::cmark_object_row(header + HEADER).0
        && !crate::weakref::is_weak_holder_header(header as *mut _)
    {
        return;
    }
    young_scanned_first(h, header);
}
#[inline(never)]
fn young_scanned_first(h: *mut Heap, header: usize) {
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
/// R-PAIR: may the collection that is running give the marker the value of a weak
/// pair with the live key `key`, the cell `header`? A value follows its key, and an old
/// key, like a handle id, is only taken for live by a young collection. So a starting
/// one gives the value of a key the marker has: one it was given, or made old. The
/// table is a weak holder, and the end judges its other pairs. A pair given at every
/// start would never die if its value names its key.
pub fn pair_follows(key: u64, header: Option<*mut crate::gc::GcHeader>) -> bool {
    let h = heap();
    if !BUILT || !h.cm.starting || h.cm.sab2 & S2_PAIRGIVES != 0 {
        return true;
    }
    let Some(header) = header else {
        return !(h.cm.ids_on && crate::gc::is_provider_word(key));
    };
    if super::contains(header as usize) {
        in_row(header as usize)
    } else {
        unsafe { crate::gc::mark_state::in_malloc_row(header) }
    }
}

/// R-JOB: this collection puts `bits`, which only a weak place may have named, into
/// a root table, after the table was scanned. The snapshot has no such edge, so the
/// marker is given the cell: at t0 by the start rule, later by the log. False:
/// the caller logs the word.
pub fn made_root(bits: u64) -> bool {
    let h = heap();
    if !BUILT || h.cm.sab2 & S2_JOBSILENT != 0 {
        return true;
    }
    if h.cm.phase == Phase::Starting && h.cm.starting {
        start_edge(word_addr(bits) - HEADER, true);
        return true;
    }
    !matches!(h.cm.phase, Phase::Marking | Phase::Done)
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
    if !BUILT {
        return false;
    }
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
    if !BUILT {
        return;
    }
    let h = heap();
    if h.cm.starting {
        h.cm.starting = false;
        STARTING.fetch_sub(1, Relaxed);
    }
    h.cm.closing = false;
    // Before the marker goes on: the holders are named as the closing step left them.
    write_owed_reports(h);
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
/// The cycle cannot be closed (no young collection can run now): the full
/// collection that follows finds it incomplete and drops it.
pub fn abandon() {
    if !BUILT {
        return;
    }
    let h = heap();
    if h.cm.phase == Phase::Done {
        h.cm.phase = Phase::Marking;
    }
}

/// `PHEAP_YOUNG_LOG`, at the end of a young collection: what the young-size
/// rule reads, what the heap holds, and per small class `bytes:pages:marked`.
#[inline(never)]
pub(super) fn young_log_line(h: &Heap) {
    if !crate::pheap::SWITCHES {
        return;
    }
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
///
/// The start marks the young cells it may promote by the word (`pass::age_window`)
/// and counts them when it is over ([`at_finish_young`]).
#[inline]
pub(super) fn born_small(h: &mut Heap, pg: Page, i: usize) {
    if !BUILT {
        return;
    }
    if h.cm.marks_births() {
        pg.fmark(i >> 6).fetch_or(1u64 << (i & 63), Relaxed);
        h.cm.live_bytes += pg.cell_words() * 8;
        h.cm.old_born += pg.cell_words() * 8;
    }
}
#[inline]
pub(super) fn born_large(h: &mut Heap, run: usize) {
    if !BUILT {
        return;
    }
    if h.cm.marks_births() {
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
    if !BUILT {
        return;
    }
    if !h.cm.live && h.cm.phase == Phase::Idle {
        return;
    }
    if h.cm.starting {
        h.cm.starting = false;
        STARTING.fetch_sub(1, Relaxed);
        crate::gc::note_handle_ids(false);
    }
    if h.cm.check != 0 && h.cm.phase == Phase::Done && h.cm.sab2 & S2_ENDUNASKED == 0 {
        judge_pairs(h);
        judge_stack_ids(h);
    }
    ids::forget(&mut h.cm);
    if matches!(h.cm.phase, Phase::Marking | Phase::Done) {
        crate::gc::cmark_log_open(false);
    }
    let complete = h.cm.phase == Phase::Done;
    h.cm.closing = false;
    h.cm.phase = Phase::Idle;
    h.cm.live = false;
    // The malloc marks go with the exact full's malloc sweep.
    forget_malloc(&mut h.cm);
    h.cm.stack = stack::MarkStack::new();
    drop(h.cm.inbox.take());
    (h.cm.cur, h.cm.cur_end) = (0, 0);
    // The marker's carried notes say that IT followed the rows. The exact trace that comes
    // now takes a carried row's words for followed by itself
    // (`gc::mark::leaf_objects::shape_discharged`), so it starts without them.
    if h.cm.sab2 & S2_EXACTNOTES == 0 || !complete {
        crate::object::shapes::clear_carried_notes_after_abort();
    }
    if !complete {
        h.cm.abandoned += 1;
        clear_fmark(h);
        (h.cm.t0_cells, h.cm.t0_words, h.cm.t0_young, h.cm.t0_stack) =
            (Vec::new(), Vec::new(), Vec::new(), (0, Vec::new()));
        (h.cm.t0_promoted, h.cm.t0_weak) = (Vec::new(), Vec::new());
        h.cm.t0_malloc = Vec::new();
        return;
    }
    h.cm.cycles += 1;
    if h.cm.check == 3 {
        t0_check(h);
        (h.cm.t0_cells, h.cm.t0_words, h.cm.t0_young, h.cm.t0_stack) =
            (Vec::new(), Vec::new(), Vec::new(), (0, Vec::new()));
        (h.cm.t0_promoted, h.cm.t0_weak) = (Vec::new(), Vec::new());
        h.cm.t0_malloc = Vec::new();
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
    if !BUILT {
        return false;
    }
    let h = heap();
    matches!(h.cm.phase, Phase::Marking | Phase::Done)
        && !h.cm.closing
        && !h.cm.exact()
        && h.cm.late == 0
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
    if !BUILT {
        return;
    }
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
/// Only the shape row each names is asked for ([`young_rows`]).
/// What is scanned is the roots and the stack, the weak holders, and any old
/// cell one of these names that the marker does not have. The remembered list
/// stays: it is the next young collection's. Returns the weak holders.
pub fn begin_end() -> Vec<usize> {
    if !BUILT {
        return Vec::new();
    }
    let h = heap();
    assert!(h.mode == Mode::Idle && ends_by_row());
    lap("begin");
    super::note_peak();
    super::alloc::retire_all();
    let h = heap();
    // The log is finished: every reference the program dropped since the
    // marker's stack ran empty.
    crate::gc::cmark_log_flush();
    if h.cm.sab2 & S2_ENDUNREAD == 0 {
        young_rows::read(h);
        lap("young_rows");
    }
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
    if !BUILT {
        return;
    }
    h.cm.live = false;
    let external = crate::gc::cmark_external_bytes().saturating_sub(h.cm.ext_t0);
    h.cm.growth = Some((h.cm.old_born, external));
    let malloc_rows = h.cm.malloc.len();
    forget_malloc(&mut h.cm);
    ids::forget(&mut h.cm);
    h.cm.cycles += 1;
    if h.cm.log {
        eprintln!(
            "[cmark-end] cycle={} live_bytes={} malloc_rows={malloc_rows} malloc_cells={} marker_cells={} logged={} log_cells={} weak_holders={} end_cells={} end_young_cells={} regions={} handed={} room={} t0_old={} slice_max_us={}",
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
            h.cm.room,
            h.cm.t0_old_bytes,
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
    (h.cm.sab, h.cm.sab2) = (0, 0);
    h.cm.read_env();
    (h.cm.on, h.cm.check, h.cm.sab) = (on, check, h.cm.sab | sab);
    h.cm.end_in_tests = false;
    crate::gc::trigger_watermark::retire_trigger_watermark();
}
/// Unit tests: in the cycle that is open births pay for no slice, so the marker reads what
/// [`step_words`] asks for and nothing else until the end.
#[cfg(test)]
pub fn births_pay_nothing_in_tests() {
    let cm = &mut heap().cm;
    assert!(cm.phase == Phase::Marking);
    cm.next_slice = usize::MAX;
}
/// Unit tests: the marks of this cycle from words that are no slots (check mode).
#[cfg(test)]
pub fn stray_in_tests() -> u64 {
    heap().cm.stray
}
/// Unit tests: the cells the checks reported as missed, and those the last one found to be
/// given by the end's own stack scan.
#[cfg(test)]
pub fn checked_in_tests() -> (u64, usize) {
    let cm = &heap().cm;
    (cm.missed, cm.stack_ids.len())
}
/// Unit tests: `out` bytes were handed out since the growth began.
#[cfg(test)]
pub fn handed_out_in_tests(out: usize) {
    let h = heap();
    h.cm.ext_born = 1 << 40;
    h.cm.out_base = handed_out(h) - out;
}
/// Unit tests: these words of [`WORDS2`], set directly.
#[cfg(test)]
pub fn sabotage2_in_tests(bits: u32) {
    heap().cm.sab2 = bits;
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
pub fn test_stress_full_now(on: bool) {
    let h = heap();
    h.stress_every_alloc = on;
    crate::gc::trigger_watermark::retire_trigger_watermark();
    let every = super::STRESS_FULL_EVERY;
    h.youngs += (every - 1).wrapping_sub(h.youngs + h.fulls) % every;
}
#[cfg(test)]
impl Cm {
    pub fn t0_old_bytes_in_tests(&self) -> usize {
        self.t0_old_bytes
    }
}
#[cfg(test)]
pub fn step_words(k: usize) -> bool {
    let h = heap();
    assert!(h.mode == Mode::Idle);
    h.cm.phase == Phase::Marking && step(&mut h.cm, k)
}
/// Unit tests: bytes marked, bytes scanned, cells scanned.
#[cfg(test)]
pub fn sums_in_tests() -> (usize, usize, u64) {
    let cm = &heap().cm;
    (cm.live_bytes, cm.scanned, cm.cells)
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
