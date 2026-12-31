//! `pheap-audit` builds: does a reference to a heap object live ONLY in
//! memory the collector does not read?
//!
//! The collector reads this thread's stack, its callee-saved registers and
//! the registered roots. A value or a raw pointer kept only in a `Vec`, a
//! `Box` or a map on the Rust heap, or in a static nobody registered, is not
//! seen: its object is freed while the program still uses it. This build finds
//! such a word when it exists, not when the program trips over it.
//!
//! WHAT IS READ. The global allocator of this build keeps every live block of
//! the Rust heap (of all threads) in a list, with its exact size and the call
//! chain that allocated it. When a collection has marked, after the weak
//! tables dropped their dead entries and the finalize hooks released what dead
//! cells own, and before the page pass frees anything, every aligned word of
//! every live block, of the writable data of the executable and of this
//! thread's static thread-local block is decoded as the stack scan decodes a
//! word (`scan::named`). A word that names an unmarked cell is a HIT.
//!
//! `PHEAP_AUDIT=late` is that moment. `PHEAP_AUDIT=early` asks earlier: after
//! the trace of every root BUT the stack. Then a hit is a cell that only the
//! stack (or nothing) keeps: the container is safe exactly as long as some
//! live frame also holds the value. Late misses a container that was lucky in
//! this build's frame layout, early does not; early also reports the weak
//! tables, which are pruned later.
//!
//! `PHEAP_AUDIT=held` asks another question at another moment: see [`held`].
//!
//! WHAT IS NOT READ: blocks of the C allocator (made by C libraries), memory
//! mapped directly, the thread-local blocks of other threads and lazily
//! allocated ones, words at unaligned addresses and compressed or tagged forms
//! the stack scan would not decode either.
//!
//! WHO OWNS A HIT. Memory is handed out zeroed, so a word of an earlier user of
//! the block cannot be read. What a `Vec` popped or a map erased can: for each
//! hit block one walk over the stack, the registers, the statics, the blocks
//! and the cells collects the words that point at it, and where the words
//! next to such a pointer read as the length of a `Vec` or `VecDeque`, the
//! bounds of an iterator or the control bytes of a hash table, they say whether
//! the hit lies in the used part. The verdict is the set of all answers:
//! `live`, `stale`, `held` (pointed at, no length known), `ref` (an inner
//! pointer), `cell` (a heap object owns the block), none = `orphan`.
//!
//! THE COLLECTOR'S OWN BLOCKS are not told apart here. Every line carries the
//! chain of the allocation; the reader (`scripts/pheap_audit_report.py`) drops
//! those whose first frame outside the standard library lies in `gc` or `pheap`
//! and is not a root holder: excluded by who allocated, never by address.
//!
//! `PHEAP_STRESS=everyalloc` (in this build): runs hold one cell, so every
//! small birth passes the slow path, and a FULL collection is due at each one.
//! After `step` collections at every second birth, then at every fourth, and so
//! on (`PHEAP_AUDIT_STEP=<step>[,<skip>]`, default 3000; `skip` births first).
//!
//! Output: `[audit]` lines on fd 2, or in `<path>.<pid>` with
//! `PHEAP_AUDIT_OUT=<path>`. Nothing here allocates from the global allocator.

use core::alloc::{GlobalAlloc, Layout};
use core::cell::Cell as Tls;
use core::ffi::{c_char, c_int, c_void};
use core::fmt::Write as _;
use core::sync::atomic::{AtomicBool, AtomicI32, AtomicU8, AtomicU64, AtomicUsize, Ordering::*};

use super::Cell;
use super::scan::{self, FORM_NAMES, Form};

#[path = "audit_held.rs"]
pub mod held;

#[cfg(not(all(
    feature = "alloc-mimalloc",
    target_arch = "x86_64",
    target_os = "linux",
    target_env = "gnu"
)))]
compile_error!("`pheap-audit` needs x86-64 Linux with glibc and `alloc-mimalloc`");

const FRAMES: usize = 14;

/// Precedes every block of the global allocator.
#[repr(C)]
struct Block {
    prev: *mut Block,
    next: *mut Block,
    size: usize,
    prefix: usize,
    serial: u64,
    thread: u64,
    pcs: [usize; FRAMES],
}
const HEAD: usize = size_of::<Block>();
const _: () = assert!(HEAD == 160);

static LOCK: AtomicBool = AtomicBool::new(false);
static FIRST: AtomicUsize = AtomicUsize::new(0);
static SERIAL: AtomicU64 = AtomicU64::new(0);

/// The list's lock. Held for the length of a walk: no block goes away under it.
struct Locked;

impl Locked {
    fn new() -> Self {
        let mut spins = 0u32;
        while LOCK
            .compare_exchange_weak(false, true, Acquire, Relaxed)
            .is_err()
        {
            spins += 1;
            if spins % 128 == 0 {
                unsafe { libc::sched_yield() };
            }
            core::hint::spin_loop();
        }
        Self
    }
}

impl Drop for Locked {
    fn drop(&mut self) {
        LOCK.store(false, Release);
    }
}

unsafe extern "C" {
    fn backtrace(array: *mut *mut c_void, size: c_int) -> c_int;
    fn getenv(name: *const c_char) -> *const c_char;
}

// 0 = not read, 1 = off, 2 = late, 3 = early, 4 = held.
static MODE: AtomicU8 = AtomicU8::new(0);

fn mode() -> u8 {
    match MODE.load(Relaxed) {
        0 => {
            let v = unsafe { getenv(c"PHEAP_AUDIT".as_ptr()) };
            let m = if v.is_null() {
                1
            } else {
                match unsafe { *v } as u8 {
                    b'e' => 3,
                    b'h' => 4,
                    0 | b'0' => 1,
                    _ => 2,
                }
            };
            MODE.store(m, Relaxed);
            m
        }
        m => m,
    }
}

/// The audit runs before the stack's cells are seeded.
pub fn early() -> bool {
    mode() == 3
}

/// The global allocator of this build.
pub struct AuditAlloc<A: GlobalAlloc>(pub A);

fn outer(layout: Layout) -> (Layout, usize) {
    let align = layout.align().max(16);
    let prefix = HEAD.next_multiple_of(align);
    // SAFETY: `align` is a power of two; the sum cannot pass `isize::MAX` for a
    // size the inner allocator could serve.
    let whole = unsafe { Layout::from_size_align_unchecked(layout.size() + prefix, align) };
    (whole, prefix)
}

unsafe impl<A: GlobalAlloc> GlobalAlloc for AuditAlloc<A> {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let (whole, prefix) = outer(layout);
        unsafe {
            let base = self.0.alloc_zeroed(whole);
            if base.is_null() {
                return base;
            }
            let user = base.add(prefix);
            let b = user.sub(HEAD) as *mut Block;
            (*b).size = layout.size();
            (*b).prefix = prefix;
            (*b).thread = libc::pthread_self() as u64;
            if mode() > 1 {
                capture(&mut (*b).pcs);
            }
            (*b).serial = SERIAL.fetch_add(1, Relaxed);
            let _locked = Locked::new();
            let first = FIRST.load(Relaxed) as *mut Block;
            (*b).next = first;
            if !first.is_null() {
                (*first).prev = b;
            }
            FIRST.store(b as usize, Relaxed);
            user
        }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        unsafe { self.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        let (whole, prefix) = outer(layout);
        unsafe {
            let b = ptr.sub(HEAD) as *mut Block;
            {
                let _locked = Locked::new();
                let (prev, next) = ((*b).prev, (*b).next);
                if prev.is_null() {
                    FIRST.store(next as usize, Relaxed);
                } else {
                    (*prev).next = next;
                }
                if !next.is_null() {
                    (*next).prev = prev;
                }
            }
            self.0.dealloc(ptr.sub(prefix), whole);
        }
    }
    // `realloc`: the trait's own (a new zeroed block, a copy, a free).
}

#[inline(never)]
fn capture(pcs: &mut [usize]) -> usize {
    #[thread_local]
    static INSIDE: Tls<bool> = Tls::new(false);
    // The unwinder's first call may allocate.
    if INSIDE.replace(true) {
        return 0;
    }
    let n = unsafe { backtrace(pcs.as_mut_ptr().cast(), pcs.len() as c_int) };
    INSIDE.set(false);
    n.max(0) as usize
}

// ---------------------------------------------------------------------------
// The schedule `PHEAP_STRESS=everyalloc`.
// ---------------------------------------------------------------------------

#[thread_local]
static EVERY: Tls<u8> = Tls::new(0); // 0 = not read, 1 = off, 2 = on
#[thread_local]
static BIRTHS: Tls<u64> = Tls::new(0);
#[thread_local]
static COLLECTIONS: Tls<u64> = Tls::new(0);
#[thread_local]
static STEP: Tls<u64> = Tls::new(3000);
#[thread_local]
static SKIP: Tls<u64> = Tls::new(0);

fn number(p: &mut *const c_char) -> Option<u64> {
    let mut n = None;
    unsafe {
        while (**p as u8).is_ascii_digit() {
            n = Some(n.unwrap_or(0) * 10 + (**p as u8 - b'0') as u64);
            *p = p.add(1);
        }
    }
    n
}

#[inline]
pub fn every_alloc() -> bool {
    match EVERY.get() {
        0 => {
            let v = unsafe { getenv(c"PHEAP_STRESS".as_ptr()) };
            let on =
                !v.is_null() && unsafe { core::ffi::CStr::from_ptr(v) }.to_bytes() == b"everyalloc";
            let mut p = unsafe { getenv(c"PHEAP_AUDIT_STEP".as_ptr()) };
            if !p.is_null() {
                if let Some(n) = number(&mut p) {
                    STEP.set(n.max(1));
                }
                if unsafe { *p } as u8 == b',' {
                    p = unsafe { p.add(1) };
                    SKIP.set(number(&mut p).unwrap_or(0));
                }
            }
            EVERY.set(if on { 2 } else { 1 });
            on
        }
        v => v == 2,
    }
}

/// A refill of a state: under `everyalloc` that is one birth.
#[inline]
pub fn note_refill() {
    if every_alloc() {
        BIRTHS.set(BIRTHS.get() + 1);
    }
}

/// Is a collection due by the schedule?
#[inline]
pub fn due() -> bool {
    if !every_alloc() {
        return false;
    }
    let births = BIRTHS.get();
    if SKIP.get() != 0 {
        if births < SKIP.get() {
            return false;
        }
        SKIP.set(0);
    }
    births >= 1u64 << (COLLECTIONS.get() / STEP.get()).min(40)
}

// ---------------------------------------------------------------------------
// The walk.
// ---------------------------------------------------------------------------

const MAX_HITS: usize = 4096;
const PER_BLOCK: u32 = 16;
const KEYS: usize = 1 << 16;
const MAX_DEAD: usize = 1 << 18;

const LIVE: u8 = 1;
const STALE: u8 = 2;
const HELD: u8 = 4;
const REF: u8 = 8;
const IN_CELL: u8 = 16;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
enum Kind {
    Heap,
    Data,
    Tls,
}

#[derive(Clone, Copy)]
struct Hit {
    kind: Kind,
    /// Start of the block (0 for a static).
    base: usize,
    size: usize,
    /// Address of the word (heap), offset in the image or in the TLS block.
    at: usize,
    word: u64,
    cell: usize,
    cell_bytes: usize,
    form: Form,
    owners: u8,
    /// The kinds of place that own the block, a bit each (`PLACES`).
    places: u8,
    serial: u64,
    pcs: [usize; FRAMES],
    /// Who else holds the cell (`held`).
    note: u8,
    /// Words of the block that somebody reads in place (`held`).
    read: u32,
}

/// In a mapping of its own: the audit's state is not part of what it reads.
struct State {
    hits: [Hit; MAX_HITS],
    keys: [(u64, u32); KEYS],
    dead: [(usize, u8); MAX_DEAD],
    n_dead: usize,
    collections: u64,
    total: u64,
    overflow: u64,
    distinct: u64,
}

static STATE: AtomicUsize = AtomicUsize::new(0);
/// One audit at a time in the process.
static BUSY: AtomicBool = AtomicBool::new(false);
static OUT: AtomicI32 = AtomicI32::new(-1);
static IMAGE: AtomicUsize = AtomicUsize::new(0);

struct Audit;

impl Audit {
    fn enter() -> Self {
        while BUSY
            .compare_exchange_weak(false, true, Acquire, Relaxed)
            .is_err()
        {
            unsafe { libc::sched_yield() };
        }
        Self
    }
    #[allow(clippy::mut_from_ref)]
    fn state(&self) -> &mut State {
        let mut at = STATE.load(Relaxed);
        if at == 0 {
            let p = unsafe {
                libc::mmap(
                    core::ptr::null_mut(),
                    size_of::<State>(),
                    libc::PROT_READ | libc::PROT_WRITE,
                    libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_NORESERVE,
                    -1,
                    0,
                )
            };
            if p == libc::MAP_FAILED {
                scan::fatal("PHEAP_AUDIT: no memory for the audit's state");
            }
            at = p as usize;
            STATE.store(at, Relaxed);
            open_out();
            banner();
        }
        // SAFETY: all-zero bytes are a valid `State`; `BUSY` makes it exclusive.
        unsafe { &mut *(at as *mut State) }
    }
}

impl Drop for Audit {
    fn drop(&mut self) {
        BUSY.store(false, Release);
    }
}

/// A line in a fixed buffer, written with one `write`.
struct Line {
    len: usize,
    buf: [u8; 4000],
}

impl Line {
    fn new() -> Self {
        Self {
            len: 0,
            buf: [0; 4000],
        }
    }
    fn send(mut self) {
        let n = self.len.min(self.buf.len() - 1);
        self.buf[n] = b'\n';
        let fd = OUT.load(Relaxed);
        unsafe { libc::write(if fd < 0 { 2 } else { fd }, self.buf.as_ptr().cast(), n + 1) };
    }
    fn chain(&mut self, name: &str, pcs: &[usize]) {
        let image = IMAGE.load(Relaxed);
        let _ = write!(self, " {name}=");
        for &pc in pcs.iter().take_while(|&&pc| pc != 0) {
            let _ = write!(self, "{:x},", pc.wrapping_sub(image));
        }
    }
}

impl core::fmt::Write for Line {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let n = s.len().min(self.buf.len() - 1 - self.len);
        self.buf[self.len..self.len + n].copy_from_slice(&s.as_bytes()[..n]);
        self.len += n;
        Ok(())
    }
}

fn open_out() {
    let v = unsafe { getenv(c"PHEAP_AUDIT_OUT".as_ptr()) };
    if v.is_null() {
        return;
    }
    let mut path = Line::new();
    let given = unsafe { core::ffi::CStr::from_ptr(v) };
    let _ = write!(
        path,
        "{}.{}\0",
        given.to_str().unwrap_or("pheap_audit"),
        unsafe { libc::getpid() }
    );
    let fd = unsafe {
        libc::open(
            path.buf.as_ptr().cast(),
            libc::O_CREAT | libc::O_APPEND | libc::O_WRONLY | libc::O_CLOEXEC,
            0o644,
        )
    };
    OUT.store(fd, Relaxed);
}

fn banner() {
    let mut info: libc::Dl_info = unsafe { core::mem::zeroed() };
    unsafe { libc::dladdr(banner as fn() as *const c_void, &mut info) };
    IMAGE.store(info.dli_fbase as usize, Relaxed);
    let mut line = Line::new();
    let _ = write!(
        line,
        "[audit] on mode={} image={:x} anchor={:x}",
        ["late", "early", "held"][mode().clamp(2, 4) as usize - 2],
        info.dli_fbase as usize,
        (banner as fn() as usize).wrapping_sub(info.dli_fbase as usize)
    );
    line.send();
}

/// A finalize hook is about to run for `cell` and will clear its header.
pub fn note_dead(cell: *mut u8) {
    if mode() != 2 {
        return;
    }
    let audit = Audit::enter();
    let st = audit.state();
    if st.n_dead < MAX_DEAD {
        st.dead[st.n_dead] = (cell as usize, unsafe { *cell });
        st.n_dead += 1;
    }
}

/// The unmarked cell `word` names in the most direct way, if that is one.
#[inline(always)]
fn names_dead(word: u64) -> Option<(Cell, Form)> {
    let tag = word >> 48;
    if word < 0x1000 || (tag != 0 && tag < 0x7FF0) {
        return None;
    }
    names_dead_slow(word)
}

#[inline(never)]
fn names_dead_slow(word: u64) -> Option<(Cell, Form)> {
    let mut best: Option<(Cell, Form)> = None;
    scan::named(word, &mut |cell, form| {
        if best.is_none_or(|(_, b)| form < b) {
            best = Some((cell, form));
        }
    });
    best.filter(|(cell, _)| super::pass::died(cell.header))
}

/// Readable memory `[lo, hi)`; `get` reads a word of it.
#[derive(Clone, Copy)]
struct Span {
    lo: usize,
    hi: usize,
}

impl Span {
    #[inline]
    fn get(self, at: usize) -> Option<usize> {
        (at >= self.lo && at + 8 <= self.hi)
            .then(|| unsafe { core::ptr::read_volatile(at as *const usize) })
    }
    #[inline]
    fn words(self, f: &mut dyn FnMut(usize, u64)) {
        let mut a = self.lo;
        while a + 8 <= self.hi {
            f(a, unsafe { core::ptr::read_volatile(a as *const u64) });
            a += 8;
        }
    }
}

/// The writable segments of the executable and this thread's block of its
/// static thread-locals.
struct Statics {
    base: usize,
    spans: [Span; 8],
    n: usize,
    tls: Span,
}

fn statics() -> Statics {
    unsafe extern "C" fn first(
        info: *mut libc::dl_phdr_info,
        _size: usize,
        data: *mut c_void,
    ) -> c_int {
        unsafe {
            let (info, out) = (&*info, &mut *(data as *mut Statics));
            out.base = info.dlpi_addr as usize;
            for i in 0..info.dlpi_phnum as usize {
                let ph = &*info.dlpi_phdr.add(i);
                let lo = (info.dlpi_addr + ph.p_vaddr) as usize;
                let (len, lo8) = (ph.p_memsz as usize, lo.next_multiple_of(8));
                if ph.p_type == libc::PT_LOAD && ph.p_flags & libc::PF_W != 0 && out.n < 8 {
                    out.spans[out.n] = Span {
                        lo: lo8,
                        hi: lo + len,
                    };
                    out.n += 1;
                } else if ph.p_type == libc::PT_TLS && !info.dlpi_tls_data.is_null() {
                    let lo = info.dlpi_tls_data as usize;
                    out.tls = Span { lo, hi: lo + len };
                }
            }
        }
        // The first object is the executable.
        1
    }
    let none = Span { lo: 0, hi: 0 };
    let mut out = Statics {
        base: 0,
        spans: [none; 8],
        n: 0,
        tls: none,
    };
    unsafe { libc::dl_iterate_phdr(Some(first), (&raw mut out).cast()) };
    out
}

fn add(st: &mut State, n: &mut usize, hit: Hit) {
    st.total += 1;
    if *n < MAX_HITS {
        st.hits[*n] = hit;
        *n += 1;
    } else {
        st.overflow += 1;
    }
}

/// What the words around the pointer `w`, read at `a`, say about `hit`.
fn owner(hit: &Hit, w: usize, a: usize, span: Span) -> u8 {
    let (base, size) = (hit.base, hit.size);
    let (end, off) = (base + size, hit.at - base);
    let inside = |p: usize| p >= base && p <= end;
    let next = |i: usize| span.get(a + 8 * i);
    let mut says = 0;
    if w == base {
        let cap = a.checked_sub(8).and_then(|a| span.get(a));
        if let (Some(cap), Some(len)) = (cap, next(1)) {
            if cap != 0 && cap <= size && size % cap == 0 && size / cap >= 8 && len <= cap {
                let one = size / cap;
                says |= if off < len * one { LIVE } else { STALE };
                // `VecDeque`: the word read as a length may be the head.
                if let Some(count) = next(2).filter(|&n| n != 0 && n <= cap && len < cap) {
                    if (off / one + cap - len) % cap < count {
                        says |= LIVE;
                    }
                }
            }
        }
        // `vec::IntoIter`: buffer, next, capacity, end.
        if let (Some(from), Some(to)) = (next(1), next(3)) {
            if inside(from) && inside(to) && from <= to {
                says |= if hit.at >= from && hit.at < to {
                    LIVE
                } else {
                    STALE
                };
            }
        }
        if says == 0 {
            says = HELD;
        }
        return says;
    }
    // A slice iterator: next, end.
    if let Some(to) = next(1).filter(|&to| inside(to) && w <= to) {
        if hit.at >= w && hit.at < to {
            says |= LIVE;
        }
    }
    // A hash table: control bytes, mask. The elements lie below them.
    if let Some(mask) = next(1).filter(|&m| m >= 3 && m < size && (m + 1).is_power_of_two()) {
        let (buckets, data) = (mask + 1, w - base);
        if w % 16 == 0 && data % buckets == 0 && data >= 8 * buckets && data + buckets + 16 == size
        {
            says |= if hit.at >= w {
                STALE
            } else {
                let index = (w - 1 - hit.at) / (data / buckets);
                let control = unsafe { core::ptr::read_volatile((w + index) as *const u8) };
                if control & 0x80 == 0 { LIVE } else { STALE }
            };
        }
    }
    if says == 0 { REF } else { says }
}

/// Bits of `Hit::places`.
const PLACES: [&str; 6] = ["stack", "reg", "data", "tls", "heap", "cell"];

/// Tell every hit in a block that `w`, read at `a`, points at.
#[inline(always)]
fn consider(hits: &mut [Hit], range: (usize, usize), w: usize, a: usize, span: Span, place: u8) {
    if w < range.0 || w > range.1 {
        return;
    }
    let from = hits.partition_point(|h| h.base + h.size < w);
    for hit in &mut hits[from..] {
        if hit.base > w {
            break;
        }
        // The first byte after a block belongs to it only as an iterator's end.
        if w == hit.base + hit.size {
            continue;
        }
        // A word of the block itself is no owner.
        if a >= hit.base && a < hit.base + hit.size {
            continue;
        }
        hit.owners |= owner(hit, w, a, span);
        hit.places |= 1 << place;
    }
}

/// The marks of a collection are final, nothing is freed yet.
pub fn before_page_pass(label: &str) {
    COLLECTIONS.set(COLLECTIONS.get() + 1);
    BIRTHS.set(0);
    match mode() {
        2 => run(label),
        4 => held::entered(label),
        _ => {}
    }
}

/// Every root but the stack is traced.
pub fn before_stack() {
    if early() {
        run("early");
    }
}

/// Audit the collection that runs.
#[inline(never)]
fn run(label: &str) {
    let audit = Audit::enter();
    let st = audit.state();
    st.collections += 1;
    let places = statics();
    let mut n = 0;
    for (kind, span, from) in places.spans[..places.n]
        .iter()
        .map(|&s| (Kind::Data, s, places.base))
        .chain([(Kind::Tls, places.tls, places.tls.lo)])
    {
        span.words(&mut |a, word| {
            if let Some((cell, form)) = names_dead(word) {
                let hit = Hit {
                    kind,
                    base: 0,
                    size: 0,
                    at: a - from,
                    word,
                    cell: cell.header as usize,
                    cell_bytes: cell.bytes,
                    form,
                    owners: 0,
                    places: 0,
                    serial: 0,
                    pcs: [0; FRAMES],
                    note: 0,
                    read: 0,
                };
                add(st, &mut n, hit);
            }
        });
    }
    let fixed = n;
    {
        let _locked = Locked::new();
        let mut b = FIRST.load(Relaxed) as *mut Block;
        while !b.is_null() {
            let block = unsafe { &*b };
            let base = b as usize + HEAD;
            let mut here = 0;
            let span = Span {
                lo: base,
                hi: base + block.size,
            };
            span.words(&mut |a, word| {
                if here < PER_BLOCK {
                    if let Some((cell, form)) = names_dead(word) {
                        here += 1;
                        let hit = Hit {
                            kind: Kind::Heap,
                            base,
                            size: block.size,
                            at: a,
                            word,
                            cell: cell.header as usize,
                            cell_bytes: cell.bytes,
                            form,
                            owners: 0,
                            places: 0,
                            serial: block.serial,
                            pcs: block.pcs,
                            note: 0,
                            read: 0,
                        };
                        add(st, &mut n, hit);
                    }
                }
            });
            b = block.next;
        }
        let hits = &mut st.hits[fixed..n];
        if !hits.is_empty() {
            hits.sort_unstable_by_key(|h| h.base);
            let last = hits[hits.len() - 1];
            let range = (hits[0].base, last.base + last.size);
            let mut b = FIRST.load(Relaxed) as *mut Block;
            while !b.is_null() {
                let base = b as usize + HEAD;
                let span = Span {
                    lo: base,
                    hi: base + unsafe { (*b).size },
                };
                span.words(&mut |a, w| consider(hits, range, w as usize, a, span, 4));
                b = unsafe { (*b).next };
            }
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
    }
    // Outside the lock: the walk over the cells allocates.
    if n > fixed {
        let hits = &mut st.hits[fixed..n];
        let last = hits[hits.len() - 1];
        let range = (hits[0].base, last.base + last.size);
        super::for_each_cell(&mut |cell| {
            let lo = cell.header as usize;
            if unsafe { *(lo as *const u64) } == 0 {
                return;
            }
            let size = unsafe { *((lo + 4) as *const u32) } as usize;
            let span = Span {
                lo,
                hi: lo + size.min(cell.bytes),
            };
            span.words(&mut |a, w| {
                let w = (w & 0xFFFF_FFFF_FFFF) as usize;
                if w >= range.0 && w <= range.1 {
                    let from = hits.partition_point(|h| h.base + h.size < w);
                    for hit in &mut hits[from..] {
                        if hit.base > w {
                            break;
                        }
                        if w < hit.base + hit.size {
                            hit.owners |= owner(hit, w, a, span) | IN_CELL;
                            hit.places |= 1 << 5;
                        }
                    }
                }
            });
        });
    }
    let mut gc = [0usize; 48];
    if n != 0 {
        capture(&mut gc);
    }
    for i in 0..n {
        report(st, i, label, &gc);
    }
    st.n_dead = 0;
}

fn mix(h: u64, w: u64) -> u64 {
    (h ^ w).wrapping_mul(0x9E37_79B9_7F4A_7C15).rotate_left(29)
}

/// Print a hit unless its kind (allocation chain, cell type, verdict) was
/// printed under this collection's chain, or under four others.
fn report(st: &mut State, i: usize, label: &str, gc: &[usize]) {
    let hit = st.hits[i];
    let mut kind = unsafe { *(hit.cell as *const u8) };
    if kind == 0 {
        for &(cell, noted) in &st.dead[..st.n_dead] {
            if cell == hit.cell {
                kind = noted;
            }
        }
    }
    let mut key = mix(hit.kind as u64 + 1, kind as u64 | (hit.owners as u64) << 8);
    for &pc in &hit.pcs {
        key = mix(key, pc as u64);
    }
    if hit.kind != Kind::Heap {
        key = mix(key, hit.at as u64);
    }
    let mut full = key;
    for &pc in gc {
        full = mix(full, pc as u64);
    }
    let seen = bump(&mut st.keys, full);
    if seen > 1 || bump(&mut st.keys, key) > 4 {
        return;
    }
    st.distinct += 1;
    let mut line = Line::new();
    let _ = write!(
        line,
        "[audit] hit n={} at={label} kind={} verdict=",
        st.collections,
        ["heap", "data", "tls"][hit.kind as usize]
    );
    let names = [
        (LIVE, "live"),
        (STALE, "stale"),
        (HELD, "held"),
        (REF, "ref"),
        (IN_CELL, "cell"),
    ];
    for (bit, name) in names {
        if hit.owners & bit != 0 {
            let _ = write!(line, "{name}+");
        }
    }
    if hit.kind == Kind::Heap && hit.owners == 0 {
        let _ = line.write_str("orphan");
    }
    let _ = line.write_str(" by=");
    for (i, name) in PLACES.iter().enumerate() {
        if hit.places & 1 << i != 0 {
            let _ = write!(line, "{name}+");
        }
    }
    let _ = write!(
        line,
        " size={} off={} word={:x} form={} type={kind} bytes={} serial={}",
        hit.size,
        hit.at - hit.base,
        hit.word,
        FORM_NAMES[hit.form as usize],
        hit.cell_bytes,
        hit.serial
    );
    line.chain("site", &hit.pcs);
    line.chain("gc", gc);
    line.send();
}

/// Count `key`; the count after it. A full table counts nothing new.
fn bump(keys: &mut [(u64, u32); KEYS], key: u64) -> u32 {
    let key = key | 1;
    let mut i = key as usize >> 8 & (KEYS - 1);
    for _ in 0..KEYS {
        if keys[i].0 == key || keys[i].0 == 0 {
            keys[i].0 = key;
            keys[i].1 += 1;
            return keys[i].1;
        }
        i = (i + 1) & (KEYS - 1);
    }
    u32::MAX
}

/// The totals, at the end of a thread that collected.
pub fn end() {
    if mode() < 2 || STATE.load(Relaxed) == 0 {
        return;
    }
    if held::on() {
        return held::end();
    }
    let audit = Audit::enter();
    let st = audit.state();
    let mut line = Line::new();
    let _ = write!(
        line,
        "[audit] end collections={} hits={} printed={} overflow={} blocks_made={}",
        st.collections,
        st.total,
        st.distinct,
        st.overflow,
        SERIAL.load(Relaxed)
    );
    line.send();
}
