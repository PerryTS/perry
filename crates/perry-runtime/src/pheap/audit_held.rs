//! `PHEAP_AUDIT=held`: where does the program run while only Rust-heap memory
//! holds a reference?
//!
//! The other two moments of the audit see a word when its object is unmarked,
//! so they need a program that drops the last other reference at that very
//! moment. A list copied out of a table is hidden from them as long as the
//! table still names the same objects. This mode asks for the PLACE instead:
//! at the entries of program code every aligned word of every live block that
//! names a heap cell is a candidate, marked or not, unless something that
//! reads the word AT ITS ADDRESS keeps the cell.
//!
//! WHEN. [`entering`] runs where the runtime takes the address of a function
//! body to call it (`closure::body_call`, the one place that does; a resolved
//! `DirectCall` calls it itself) and before a module's init function. With
//! `PHEAP_STRESS=everyalloc` it also runs at each collection, which names the
//! places that hold a word across a birth.
//!
//! WHO READS A WORD. Nothing is known by name. For each audit the registered
//! root scanners run once in copy mode and report the address of every slot
//! they are shown ([`slot`]), and the traced slots of every cell are walked:
//! a word at such an address is no candidate. A scanner that shows a copy of
//! its word (a key taken out of a hash map) reports a slot on the stack; then
//! only the VALUE is known, and the word is printed with `copied`. The prunes
//! of the address-keyed tables run once with the answer "alive" and give the
//! values they ask about: `pruned`.
//!
//! WHO ELSE HOLDS THE CELL. `held=<n>`: so many of the block's words name a
//! cell that the handle scanner reads (`HeldValues`, `RootedSlice`, the handle
//! stack) or that a live `RuntimeHandle` names while the stack does too
//! (`PinnedValues`, a handle in a local). A block all of whose words are held
//! is safe while those handles live. `loose=<n>`: a live `RuntimeHandle` names
//! the cell but no word of the stack does, so the handle itself lies in memory
//! nobody reads: it holds nothing. `read=<n>`: so many other words of the block
//! are read in place, so its container is known and the words listed here are
//! left over from elements that were moved out, or weak. With `read=0` no
//! reader knows the block. `onstack=<n>`: a word of the stack or a register names the
//! cell; the collector reads it too, but nothing promises that it stays there.
//!
//! WHO OWNS THE BLOCK. `from=`: which roots reach it through Rust blocks: the
//! statics and thread-locals (a table), a heap cell, the stack (a list of a
//! frame that runs now). `frame=` is the outermost frame whose memory points
//! at the block or at a block above it. `verdict=` is `owner`'s.
//!
//! WHAT SAMPLING MISSES. An audit runs at the first `FIRST` entries of a call
//! chain (its inner [`KEY_FRAMES`] frames) and at each power of two after
//! that, at most `MAX` times in a process (`PHEAP_AUDIT_HELD=<first>[,<max>]`;
//! the end line counts what was left out). A list that is empty at all of
//! these is not seen, nor is one on a path no program takes, nor a word in the
//! forms the header of `audit` names as unread.

use super::*;
use core::sync::atomic::AtomicU32;

const KEY_FRAMES: usize = 9;
const CALL_FRAMES: usize = 24;
const MAX_SLOTS: usize = 1 << 21;
const MAX_VALUES: usize = 1 << 20;
const MAX_BLOCKS: usize = 1 << 21;
const MAX_FOUND: usize = 1 << 16;
const FIRST_AUDITS: u32 = 2;
const MAX_AUDITS: u32 = 4000;
/// Words of one block that are looked at.
const WORDS_PER_BLOCK: usize = 256;
/// Audits that look at one kind of place that was never the worst answer.
const MAX_LOOKS: u32 = 64;

/// Bits of `Hit::note`.
const HELD_CELL: u8 = 1;
const ON_STACK: u8 = 2;
const COPIED: u8 = 4;
const PRUNED: u8 = 8;
const LOOSE: u8 = 16;

const FROM_STATIC: u8 = 1;
const FROM_CELL: u8 = 2;
const FROM_STACK: u8 = 4;

struct List<T, const N: usize> {
    n: usize,
    lost: usize,
    of: [T; N],
}

impl<T: Copy + Ord, const N: usize> List<T, N> {
    fn push(&mut self, value: T) {
        if self.n < N {
            self.of[self.n] = value;
            self.n += 1;
        } else {
            self.lost += 1;
        }
    }
    fn sort(&mut self) {
        self.of[..self.n].sort_unstable();
    }
    fn has(&self, value: T) -> bool {
        self.of[..self.n].binary_search(&value).is_ok()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Known {
    base: usize,
    size: usize,
    from: u8,
    /// The highest stack address that leads here.
    at: usize,
}

struct Memory {
    /// Addresses a scanner, a prune or the trace reads.
    slots: List<usize, MAX_SLOTS>,
    /// Cells (their headers), by who names them.
    copied: List<usize, MAX_VALUES>,
    pruned: List<usize, MAX_VALUES>,
    held: List<usize, MAX_VALUES>,
    handles: List<usize, MAX_VALUES>,
    stack: List<usize, MAX_VALUES>,
    /// Words of cells that point outside the page heap.
    outside: List<usize, MAX_VALUES>,
    blocks: List<Known, MAX_BLOCKS>,
    queue: [u32; MAX_BLOCKS],
    found: [Hit; MAX_FOUND],
    n_found: usize,
    /// The block of the list of live handles, which only this build has.
    own: usize,
    keys: [(u64, u32); KEYS],
    calls: [(u64, u32); KEYS],
    audits: u32,
    places: u64,
    lost: u64,
}

static MEMORY: AtomicUsize = AtomicUsize::new(0);
static FIRST_N: AtomicU32 = AtomicU32::new(0);
static MAX_N: AtomicU32 = AtomicU32::new(MAX_AUDITS);
static ENTRIES: AtomicU64 = AtomicU64::new(0);
static LEFT_OUT: AtomicU64 = AtomicU64::new(0);
static CHECKED: AtomicBool = AtomicBool::new(false);

#[thread_local]
static INSIDE: Tls<bool> = Tls::new(false);
/// 0: no gathering, 1: any scanner, 2: the handles' scanner.
#[thread_local]
static GATHER: Tls<u8> = Tls::new(0);

#[inline]
pub(super) fn on() -> bool {
    mode() == 4
}

/// The state's memory. Exclusive while `Audit` is entered; [`slot`] writes to
/// it while [`gather`] runs, so nobody holds a reference to it across that.
fn memory(_audit: &Audit) -> *mut Memory {
    let mut at = MEMORY.load(Relaxed);
    if at == 0 {
        let p = unsafe {
            libc::mmap(
                core::ptr::null_mut(),
                size_of::<Memory>(),
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_NORESERVE,
                -1,
                0,
            )
        };
        if p == libc::MAP_FAILED {
            scan::fatal("PHEAP_AUDIT=held: no memory for the audit's state");
        }
        at = p as usize;
        MEMORY.store(at, Relaxed);
    }
    // All-zero bytes are a valid `Memory`.
    at as *mut Memory
}

/// The cell a word names in the most direct way.
#[inline(always)]
fn cell_named(word: u64) -> Option<(Cell, Form)> {
    let tag = word >> 48;
    if word < 0x1000 || (tag != 0 && tag < 0x7FF0) {
        return None;
    }
    cell_named_slow(word)
}

#[inline(never)]
fn cell_named_slow(word: u64) -> Option<(Cell, Form)> {
    let mut best: Option<(Cell, Form)> = None;
    scan::named(word, &mut |cell, form| {
        if best.is_none_or(|(_, b)| form < b) {
            best = Some((cell, form));
        }
    });
    // `end` and `bias` guesses name the neighbour of a cell more often than the cell.
    best.filter(|(_, form)| *form <= Form::Interior)
}

fn list_cells<const N: usize>(list: &mut List<usize, N>, word: u64) {
    if let Some((cell, _)) = cell_named(word) {
        list.push(cell.header as usize);
    }
}

/// A root scanner was shown the word at `address`.
#[inline(always)]
pub fn slot(address: usize, word: u64) {
    if GATHER.get() != 0 {
        slot_slow(address, word);
    }
}

#[inline(never)]
fn slot_slow(address: usize, word: u64) {
    // SAFETY: `GATHER` is set only while this thread runs `gather`, which holds
    // `Audit` and no reference to the memory while a scanner runs.
    let memory = unsafe { &mut *(MEMORY.load(Relaxed) as *mut Memory) };
    if GATHER.get() == 2 {
        list_cells(&mut memory.held, word);
    }
    if address == 0 || scan::on_this_stack(address) {
        list_cells(&mut memory.copied, word);
    } else {
        memory.slots.push(address);
    }
}

/// The scanner that runs next: does it read the handles?
pub fn next_scanner(handles: bool) {
    GATHER.set(if handles { 2 } else { 1 });
}

/// The runtime is about to run program code.
#[inline(always)]
pub fn entering() {
    if on() {
        entered("call");
    }
}

fn limits() -> (u32, u32) {
    if FIRST_N.load(Relaxed) == 0 {
        let mut p = unsafe { getenv(c"PHEAP_AUDIT_HELD".as_ptr()) };
        let mut first = FIRST_AUDITS;
        if !p.is_null() {
            first = number(&mut p).map_or(first, |n| n.max(1) as u32);
            if unsafe { *p } as u8 == b',' {
                p = unsafe { p.add(1) };
                MAX_N.store(number(&mut p).unwrap_or(0) as u32, Relaxed);
            }
        }
        FIRST_N.store(first, Relaxed);
    }
    (FIRST_N.load(Relaxed), MAX_N.load(Relaxed))
}

struct Inside;
impl Drop for Inside {
    fn drop(&mut self) {
        INSIDE.set(false);
    }
}

#[inline(never)]
pub(super) fn entered(label: &str) {
    if INSIDE.replace(true) {
        return;
    }
    let _inside = Inside;
    ENTRIES.fetch_add(1, Relaxed);
    let mut pcs = [0usize; CALL_FRAMES + 2];
    capture(&mut pcs);
    // The two inner frames are this one and `capture`.
    let call: [usize; CALL_FRAMES] = core::array::from_fn(|i| pcs[i + 2]);
    let (first, max) = limits();
    if !CHECKED.swap(true, Relaxed) {
        check();
    }
    {
        let audit = Audit::enter();
        audit.state();
        let shared = memory(&audit);
        // SAFETY: `Audit` is entered; the reference ends before `audit_now`.
        let memory = unsafe { &mut *shared };
        let mut key = 1;
        for &pc in &call[..KEY_FRAMES] {
            key = mix(key, pc as u64);
        }
        let n = bump(&mut memory.calls, key);
        if n > first && !n.is_power_of_two() || n == u32::MAX {
            return;
        }
        if n == 1 {
            // Every chain once, place or not: the coverage of a corpus.
            let mut line = Line::new();
            let _ = write!(line, "[audit] call at={label}");
            line.chain("gc", &call);
            line.send();
        }
        if memory.audits >= max {
            LEFT_OUT.fetch_add(1, Relaxed);
            return;
        }
        memory.audits += 1;
        scan::from_entry(|| audit_now(shared, label, &call));
    }
}

/// Everything that is read outside the block list's lock: scanners and the
/// walk over the cells allocate.
fn gather(shared: *mut Memory) {
    // SAFETY: `Audit` is entered. The reference ends before the scanners run.
    let memory = unsafe { &mut *shared };
    memory.slots.n = 0;
    memory.copied.n = 0;
    memory.pruned.n = 0;
    memory.held.n = 0;
    memory.handles.n = 0;
    memory.stack.n = 0;
    memory.outside.n = 0;
    memory.n_found = 0;
    GATHER.set(1);
    crate::gc::audit_visit_roots();
    GATHER.set(0);
    // SAFETY: as above; no scanner runs any more.
    let memory = unsafe { &mut *shared };
    memory.own =
        crate::gc::audit_visit_live_handles(&mut |word| list_cells(&mut memory.handles, word));
    if scan::scanning() {
        scan::for_each_word(&mut |word, _| list_cells(&mut memory.stack, word));
    }
    super::super::for_each_cell(&mut |cell| {
        if unsafe { *(cell.header as *const u64) } == 0 {
            return;
        }
        crate::gc::audit_visit_cell_slots(cell.header, &mut |at| {
            if !super::super::contains(at) {
                memory.slots.push(at);
            }
        });
        let lo = cell.header as usize;
        let size = unsafe { *((lo + 4) as *const u32) } as usize;
        let span = Span {
            lo,
            hi: lo + size.min(cell.bytes),
        };
        span.words(&mut |_, w| {
            let (tag, w) = (w >> 48, (w & 0xFFFF_FFFF_FFFF) as usize);
            if w >= 0x1_0000 && (tag == 0 || tag >= 0x7FF0) && !super::super::contains(w) {
                memory.outside.push(w);
            }
        });
    });
    memory.slots.sort();
    memory.copied.sort();
    memory.held.sort();
    memory.handles.sort();
    memory.stack.sort();
}

fn audit_now(shared: *mut Memory, label: &str, call: &[usize; CALL_FRAMES]) {
    gather(shared);
    // SAFETY: `Audit` is entered and nothing else gathers.
    let memory = unsafe { &mut *shared };
    {
        let _locked = Locked::new();
        let mut b = FIRST.load(Relaxed) as *mut Block;
        while !b.is_null() {
            find(memory, unsafe { &*b }, b as usize + HEAD, call);
            b = unsafe { (*b).next };
        }
    }
    if memory.n_found == 0 {
        return;
    }
    let pruned = &mut memory.pruned;
    crate::gc::audit_ask_prunes(&mut |address| list_cells(pruned, address as u64));
    memory.pruned.sort();
    {
        let _locked = Locked::new();
        reach(memory);
        owners(memory);
    }
    let mut frames = Frames::new();
    frames.read();
    report_all(memory, label, call, &frames);
}

/// The words of one block that name a cell and that nothing reads there.
fn find(memory: &mut Memory, block: &Block, base: usize, call: &[usize; CALL_FRAMES]) {
    let span = Span {
        lo: base,
        hi: base + block.size,
    };
    let start = memory.n_found;
    let mut read = 0;
    if base == memory.own {
        return;
    }
    // A block of this kind was shown at this call as used and unheld: nothing
    // more to say. One that was only held or unused may still turn worse.
    let kind = place_key(&block.pcs, call);
    if count(&memory.keys, kind ^ SAID) >= 2 || count(&memory.keys, kind ^ LOOKED) >= MAX_LOOKS {
        return;
    }
    span.words(&mut |at, word| {
        let Some((cell, form)) = cell_named(word) else {
            return;
        };
        if memory.n_found - start >= WORDS_PER_BLOCK {
            return;
        }
        if memory.slots.has(at) {
            read += 1;
            return;
        }
        let header = cell.header as usize;
        let flags = unsafe { (*(header as *const crate::gc::GcHeader)).gc_flags };
        if flags & crate::gc::GC_FLAG_PINNED != 0 {
            return;
        }
        let mut note = 0;
        for (bit, list) in [
            (HELD_CELL, &memory.held),
            (ON_STACK, &memory.stack),
            (COPIED, &memory.copied),
        ] {
            if list.has(header) {
                note |= bit;
            }
        }
        if memory.handles.has(header) {
            note |= if note & ON_STACK != 0 {
                HELD_CELL
            } else {
                LOOSE
            };
        }
        if memory.n_found == MAX_FOUND {
            memory.lost += 1;
            return;
        }
        memory.found[memory.n_found] = Hit {
            kind: Kind::Heap,
            base,
            size: block.size,
            at,
            word,
            cell: header,
            cell_bytes: cell.bytes,
            form,
            owners: 0,
            places: 0,
            serial: block.serial,
            pcs: block.pcs,
            note,
            read: 0,
        };
        memory.n_found += 1;
    });
    for hit in &mut memory.found[start..memory.n_found] {
        hit.read = read;
    }
}

const SAID: u64 = 0x5555_0000;
const LOOKED: u64 = 0x3333_0000;

/// The kind of place: who made the block, and the inner frames of the call.
fn place_key(pcs: &[usize; FRAMES], call: &[usize; CALL_FRAMES]) -> u64 {
    let mut key = 7;
    for &pc in pcs.iter().chain(&call[..4]) {
        key = mix(key, pc as u64);
    }
    key
}

/// The count of `key`, unchanged.
fn count(keys: &[(u64, u32); KEYS], key: u64) -> u32 {
    let key = key | 1;
    let mut i = key as usize >> 8 & (KEYS - 1);
    for _ in 0..KEYS {
        match keys[i].0 {
            0 => return 0,
            k if k == key => return keys[i].1,
            _ => i = (i + 1) & (KEYS - 1),
        }
    }
    0
}

/// Which roots reach which block.
fn reach(memory: &mut Memory) {
    let Memory {
        blocks,
        queue,
        outside,
        ..
    } = memory;
    blocks.n = 0;
    let mut b = FIRST.load(Relaxed) as *mut Block;
    while !b.is_null() {
        blocks.push(Known {
            base: b as usize + HEAD,
            size: unsafe { (*b).size },
            from: 0,
            at: 0,
        });
        b = unsafe { (*b).next };
    }
    blocks.sort();
    let n = blocks.n;
    let all = &mut blocks.of[..n];
    if all.is_empty() {
        return;
    }
    let (lo, hi) = (all[0].base, all[n - 1].base + all[n - 1].size);
    let index = |all: &[Known], w: usize| {
        if w < lo || w > hi {
            return None;
        }
        let i = all.partition_point(|k| k.base <= w).checked_sub(1)?;
        (w <= all[i].base + all[i].size).then_some(i)
    };
    let places = statics();
    // The highest stack address first: the first to reach a block names it.
    let (mut low, mut top) = (0, 0);
    if scan::scanning() {
        (low, top) = scan::for_each_word(&mut |_, _| {});
    }
    for from in [FROM_STATIC, FROM_CELL, FROM_STACK] {
        let mut fill = 0;
        let mut reached = |all: &mut [Known], w: usize, at: usize, fill: &mut usize| {
            if let Some(i) = index(all, w) {
                if all[i].from & from == 0 {
                    all[i].from |= from;
                    if from == FROM_STACK {
                        all[i].at = at;
                    }
                    queue[*fill] = i as u32;
                    *fill += 1;
                }
            }
        };
        match from {
            FROM_STATIC => {
                for &span in &places.spans[..places.n] {
                    span.words(&mut |_, w| reached(all, w as usize, 0, &mut fill));
                }
                places
                    .tls
                    .words(&mut |_, w| reached(all, w as usize, 0, &mut fill));
            }
            FROM_CELL => {
                for &w in &outside.of[..outside.n] {
                    reached(all, w, 0, &mut fill);
                }
            }
            _ => {
                let mut a = top;
                while a > low {
                    a -= 8;
                    let w = unsafe { core::ptr::read_volatile(a as *const usize) };
                    reached(all, w, a, &mut fill);
                }
                scan::for_each_word(&mut |w, a| {
                    if a < scan::REGS {
                        reached(all, w as usize, 0, &mut fill);
                    }
                });
            }
        }
        let mut next = 0;
        while next < fill {
            let i = queue_at(queue, next);
            next += 1;
            let (base, size, at) = (all[i].base, all[i].size, all[i].at);
            let span = Span {
                lo: base,
                hi: base + size,
            };
            span.words(&mut |_, w| {
                if let Some(j) = index(all, w as usize) {
                    if all[j].from & from == 0 {
                        all[j].from |= from;
                        all[j].at = at;
                        queue[fill] = j as u32;
                        fill += 1;
                    }
                }
            });
        }
    }
}

fn queue_at(queue: &[u32; MAX_BLOCKS], i: usize) -> usize {
    queue[i] as usize
}

/// What the words that point at a found block say about its used part.
fn owners(memory: &mut Memory) {
    let hits = &mut memory.found[..memory.n_found];
    hits.sort_unstable_by_key(|h| h.base);
    let last = hits[hits.len() - 1];
    let range = (hits[0].base, last.base + last.size);
    for known in &memory.blocks.of[..memory.blocks.n] {
        let span = Span {
            lo: known.base,
            hi: known.base + known.size,
        };
        span.words(&mut |a, w| consider(hits, range, w as usize, a, span, 4));
    }
    let places = statics();
    for &span in &places.spans[..places.n] {
        span.words(&mut |a, w| consider(hits, range, w as usize, a, span, 2));
    }
    let span = places.tls;
    span.words(&mut |a, w| consider(hits, range, w as usize, a, span, 3));
    if scan::scanning() {
        let none = Span { lo: 0, hi: 0 };
        let (low, top) = scan::for_each_word(&mut |w, a| {
            if a < scan::REGS {
                consider(hits, range, w as usize, 0, none, 1);
            }
        });
        let span = Span { lo: low, hi: top };
        span.words(&mut |a, w| consider(hits, range, w as usize, a, span, 0));
    }
}

/// The frames of this thread: where each ends and which code runs in it.
struct Frames {
    n: usize,
    of: [(usize, usize); 256],
}

impl Frames {
    fn new() -> Self {
        Self {
            n: 0,
            of: [(0, 0); 256],
        }
    }
    fn read(&mut self) {
        unsafe extern "C" {
            fn _Unwind_Backtrace(
                step: unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int,
                data: *mut c_void,
            ) -> c_int;
            fn _Unwind_GetCFA(context: *mut c_void) -> usize;
            fn _Unwind_GetIP(context: *mut c_void) -> usize;
        }
        unsafe extern "C" fn step(context: *mut c_void, data: *mut c_void) -> c_int {
            unsafe {
                let frames = &mut *(data as *mut Frames);
                if frames.n == frames.of.len() {
                    return 5;
                }
                frames.of[frames.n] = (_Unwind_GetCFA(context), _Unwind_GetIP(context));
                frames.n += 1;
            }
            0
        }
        unsafe { _Unwind_Backtrace(step, (self as *mut Self).cast()) };
    }
    /// The code of the frame that holds `address`. libgcc gives with a frame's
    /// code the stack pointer the frame below started from, its own low end.
    fn code(&self, address: usize) -> usize {
        self.of[..self.n]
            .iter()
            .take_while(|(low, _)| *low <= address)
            .last()
            .map_or(0, |(_, pc)| *pc)
    }
}

fn report_all(memory: &mut Memory, label: &str, call: &[usize; CALL_FRAMES], frames: &Frames) {
    let mut i = 0;
    while i < memory.n_found {
        let base = memory.found[i].base;
        let mut end = i;
        let mut counts = [0u32; 5];
        // The word that says most: in the used part, held by nobody else.
        let mut best = i;
        let rank = |h: &Hit| {
            let used = h.owners & (LIVE | HELD | REF) != 0;
            let unheld = h.note & HELD_CELL == 0;
            (used && unheld, h.owners & LIVE != 0, unheld)
        };
        while end < memory.n_found && memory.found[end].base == base {
            let cell = memory.found[end].cell;
            if memory.pruned.has(cell) {
                memory.found[end].note |= PRUNED;
            }
            let hit = &memory.found[end];
            for (bit, count) in counts.iter_mut().enumerate() {
                *count += u32::from(hit.note & 1 << bit != 0);
            }
            if rank(hit) > rank(&memory.found[best]) {
                best = end;
            }
            end += 1;
        }
        let words = end - i;
        let known = memory.blocks.of[..memory.blocks.n]
            .binary_search_by_key(&base, |k| k.base)
            .map(|k| memory.blocks.of[k])
            .unwrap_or(Known {
                base,
                size: 0,
                from: 0,
                at: 0,
            });
        i = end;
        // Used and held by nobody is the worst answer; `HELD` alone says that
        // the block's length is not known, so it counts as used.
        let hit = memory.found[best];
        let used = hit.owners & (LIVE | HELD | REF) != 0;
        let worst = used && hit.note & HELD_CELL == 0;
        let kind = place_key(&hit.pcs, call);
        bump(&mut memory.keys, kind ^ LOOKED);
        let said = if worst { SAID } else { !SAID };
        if bump(&mut memory.keys, kind ^ said) > 2 {
            continue;
        }
        print(
            &hit,
            &known,
            words,
            counts,
            label,
            call,
            frames.code(known.at),
        );
        memory.places += 1;
    }
}

fn print(
    hit: &Hit,
    known: &Known,
    words: usize,
    counts: [u32; 5],
    label: &str,
    call: &[usize; CALL_FRAMES],
    frame: usize,
) {
    let mut line = Line::new();
    let _ = write!(line, "[audit] place at={label} from=");
    for (bit, name) in [
        (FROM_STATIC, "static"),
        (FROM_CELL, "cell"),
        (FROM_STACK, "stack"),
    ] {
        if known.from & bit != 0 {
            let _ = write!(line, "{name}+");
        }
    }
    let _ = write!(
        line,
        " verdict={}{}{}{} words={words} held={} onstack={} copied={} pruned={} loose={} read={} size={} off={} \
         word={:x} form={} type={} bytes={} serial={}",
        if hit.owners & LIVE != 0 { "live+" } else { "" },
        if hit.owners & STALE != 0 {
            "stale+"
        } else {
            ""
        },
        if hit.owners & HELD != 0 { "held+" } else { "" },
        if hit.owners & REF != 0 { "ref+" } else { "" },
        counts[0],
        counts[1],
        counts[2],
        counts[3],
        counts[4],
        hit.read,
        hit.size,
        hit.at - hit.base,
        hit.word,
        FORM_NAMES[hit.form as usize],
        unsafe { *(hit.cell as *const u8) },
        hit.cell_bytes,
        hit.serial
    );
    line.chain("frame", &[frame]);
    line.chain("site", &hit.pcs);
    line.chain("gc", call);
    line.send();
}

/// THE SELF-CHECK, once in a process that audits: a list of a cell that nobody
/// reads is found, the same list in a `HeldValues` is not, and a list beside
/// a `PinnedValues` of its values is found as held.
#[inline(never)]
fn check() {
    let make = |text: &[u8]| {
        let string = crate::string::js_string_from_bytes(text.as_ptr(), text.len() as u32);
        f64::from_bits(crate::value::STRING_TAG | string as u64)
    };
    let (a, b, c) = (
        make(b"held audit: a list nobody reads"),
        make(b"held audit: a list of held values"),
        make(b"held audit: a list beside a pin"),
    );
    let plain = core::hint::black_box(vec![a]);
    let mut held = crate::gc::HeldValues::new();
    held.push(b);
    let beside = core::hint::black_box(vec![c]);
    let pin = crate::gc::PinnedValues::new([c]);
    let seen = {
        let audit = Audit::enter();
        audit.state();
        let shared = memory(&audit);
        scan::from_entry(|| {
            gather(shared);
            // SAFETY: `Audit` is entered and nothing else gathers.
            let memory = unsafe { &mut *shared };
            let _locked = Locked::new();
            [plain.as_ptr(), held.as_ptr(), beside.as_ptr()].map(|p| {
                memory.n_found = 0;
                let b = (p as usize - HEAD) as *const Block;
                find(
                    memory,
                    unsafe { &*b },
                    p as usize,
                    &[p as usize; CALL_FRAMES],
                );
                (memory.n_found, memory.found[0].note & HELD_CELL)
            })
        })
    };
    drop(core::hint::black_box((plain, held, beside, pin)));
    let good = matches!(seen, [(1, 0), (0, _), (1, HELD_CELL)]);
    let mut line = Line::new();
    let _ = write!(
        line,
        "[audit] selfcheck {} {seen:?}",
        if good { "ok" } else { "FAILED" }
    );
    line.send();
    assert!(good, "PHEAP_AUDIT=held does not see its own planted list");
}

/// The totals.
pub(super) fn end() {
    if MEMORY.load(Relaxed) == 0 {
        return;
    }
    let audit = Audit::enter();
    // SAFETY: `Audit` is entered and nothing gathers.
    let memory = unsafe { &*memory(&audit) };
    let mut line = Line::new();
    let _ = write!(
        line,
        "[audit] end entries={} chains={} audits={} left_out={} places={} lost={}",
        ENTRIES.load(Relaxed),
        memory.calls.iter().filter(|k| k.0 != 0).count(),
        memory.audits,
        LEFT_OUT.load(Relaxed),
        memory.places,
        memory.lost + memory.slots.lost as u64 + memory.blocks.lost as u64
    );
    line.send();
}

#[cfg(test)]
#[path = "held_tests.rs"]
mod tests;
