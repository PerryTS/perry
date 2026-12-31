//! Ids and lifetime of the writable side: WritableStream, TransformStream and
//! writers are band ids over records in process-wide tables (`state.rs`).
//!
//! An id lives as long as something names it. A full trace reaches a record
//! only through a word that holds its id ([`observe`]), and the record's own
//! values are edges of that id; minors keep every record. When the trace ends,
//! the records nothing named are removed and their ids can be given out again,
//! so an id never names two streams that a program can still tell apart. A
//! closed stream is no different: it keeps its id while a value names it.
//!
//! **Rust frames.** A native function holds an id in a local, which no trace
//! sees. Every access to a record therefore stamps it with the current epoch,
//! and a trace keeps what was accessed since the trace before it began. A
//! frame that calls JS, where many traces can run, pins its id ([`pin`]).
//!
//! **Threads.** The tables are shared, but a trace knows one thread's heap:
//! it judges only the records its thread made.
//!
//! **Locking.** `observe` and the scanner lock the tables, so no lock may be
//! held across an allocation on the JS heap. The allocator's lock is a leaf.

use super::gc::StreamRootVisitor;
use super::state;
use super::{
    STREAM_ALLOC_END, STREAM_BYOB_REQUEST_BIT, STREAM_CONTROLLER_BIT, STREAM_HANDLE_ID_END,
    STREAM_HANDLE_ID_START, ensure_gc_registered, stream_value,
};
use std::cell::Cell;
use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

type Mark = extern "C" fn(u64, *mut c_void);
unsafe extern "C" {
    fn perry_ffi_gc_request_handle_collection(grown: usize, left: usize);
    fn perry_ffi_gc_register_fetch_trace(
        phase: extern "C" fn(u32),
        observe: extern "C" fn(u64, Mark, *mut c_void) -> bool,
        is_live: extern "C" fn(u64) -> bool,
    );
}

const BAND: usize = STREAM_ALLOC_END - STREAM_HANDLE_ID_START;
/// Records carry no GC payload, so their number never reaches the heap's own
/// triggers: this many new ones (or as many as survived the last trace) ask
/// for a full trace.
const MIN_TRIGGER: usize = 4096;

struct IdAlloc {
    /// Next never-yet-used id.
    next: usize,
    /// Ids whose records a trace removed, oldest first.
    free: VecDeque<usize>,
}

// Keep the streams initializer out of globals merged with unrelated fetch state.
#[cfg_attr(
    target_vendor = "apple",
    unsafe(link_section = "__DATA,__perry_streams")
)]
static IDALLOC: std::sync::LazyLock<Mutex<IdAlloc>> = std::sync::LazyLock::new(|| {
    Mutex::new(IdAlloc {
        next: STREAM_HANDLE_ID_START,
        free: VecDeque::new(),
    })
});

#[derive(Clone, Copy)]
pub(super) struct Epoch {
    /// Names this thread in the shared tables; 0 until its first record.
    thread: u64,
    /// Counts the traces of this thread. Never repeats a value.
    current: u64,
    /// A record stamped since then was accessed after the last trace began.
    young_since: u64,
    /// The running trace keeps records stamped since then; `None` outside one.
    judged_from: Option<u64>,
    /// New ids since the last trace began, and how many ask for the next.
    births: usize,
    trigger_at: usize,
}

perry_runtime::perry_thread_local! {
    static EPOCH: Cell<Epoch> = const {
        Cell::new(Epoch {
            thread: 0,
            current: 1,
            young_since: 1,
            judged_from: None,
            births: 0,
            trigger_at: MIN_TRIGGER,
        })
    };
}

fn with_epoch<R>(f: impl FnOnce(&mut Epoch) -> R) -> R {
    EPOCH.with(|cell| {
        let mut epoch = cell.get();
        let result = f(&mut epoch);
        cell.set(epoch);
        result
    })
}

/// A record and what a trace knows of it.
pub(super) struct Kept<T> {
    pub(super) data: T,
    thread: u64,
    accessed: u64,
    reached: u64,
}

/// The questions a trace asks of a record of any table.
pub(super) trait Judged {
    /// Does the running trace of `epoch` release this record?
    fn is_dead(&self, epoch: &Epoch) -> bool;
    /// Note that a word names the record. True the first time in a trace.
    fn reach(&mut self, epoch: &Epoch) -> bool;
    /// May a Rust frame hold the id? The running trace treats it as a root.
    fn is_root(&self, epoch: &Epoch) -> bool;
}

impl<T> Kept<T> {
    pub(super) fn new(data: T) -> Self {
        let epoch = EPOCH.with(Cell::get);
        Self {
            data,
            thread: epoch.thread,
            accessed: epoch.current,
            reached: 0,
        }
    }

    #[inline]
    pub(super) fn access(&mut self) -> &mut T {
        self.accessed = EPOCH.with(Cell::get).current;
        &mut self.data
    }

    /// Does the next full trace release this record of ours if no word names it?
    pub(super) fn next_trace_judges(&self) -> bool {
        self.accessed < EPOCH.with(Cell::get).young_since
    }

    /// Is the record of this thread, whose heap its values are in?
    pub(super) fn is_ours(&self) -> bool {
        self.thread == EPOCH.with(Cell::get).thread
    }
}

impl<T> Judged for Kept<T> {
    fn is_dead(&self, epoch: &Epoch) -> bool {
        self.thread == epoch.thread
            && self.reached != epoch.current
            && (epoch.judged_from).is_some_and(|from| self.accessed < from)
    }

    fn reach(&mut self, epoch: &Epoch) -> bool {
        self.thread == epoch.thread
            && epoch.judged_from.is_some()
            && std::mem::replace(&mut self.reached, epoch.current) != epoch.current
    }

    fn is_root(&self, epoch: &Epoch) -> bool {
        self.thread == epoch.thread && (epoch.judged_from).is_some_and(|from| self.accessed >= from)
    }
}

/// Install the trace of this thread's Fetch and stream ids: the runtime takes
/// one provider for both bands, once per thread.
pub(crate) fn register_handle_trace() {
    unsafe { perry_ffi_gc_register_fetch_trace(phase, observe, is_live) };
}

fn ids_left() -> usize {
    let ids = IDALLOC.lock().unwrap();
    STREAM_ALLOC_END - ids.next + ids.free.len()
}

/// Before the ids of a stream or a writer are taken, with no table lock held: an owed
/// trace runs here. With too few ids left, those nothing names are freed first. A
/// transform takes one more id after its writable side's.
pub(super) fn birth_point() {
    perry_runtime::gc::handle_birth_point();
    let mut round = 0;
    while ids_left() < 2 && perry_runtime::gc::perry_ffi_gc_free_handle_ids(round) {
        round += 1;
    }
}

/// Allocate an id. May be called with table locks held.
pub(super) fn next_stream_id() -> usize {
    let request = with_epoch(|epoch| {
        if epoch.thread == 0 {
            static THREADS: AtomicU64 = AtomicU64::new(1);
            epoch.thread = THREADS.fetch_add(1, Ordering::Relaxed);
            register_handle_trace();
        }
        epoch.births += 1;
        (epoch.births % epoch.trigger_at == 0).then_some(epoch.births)
    });
    ensure_gc_registered();
    perry_runtime::gc::perry_ffi_gc_handle_born();
    if let Some(births) = request {
        unsafe { perry_ffi_gc_request_handle_collection(births, ids_left()) };
    }
    let mut ids = IDALLOC.lock().unwrap();
    if let Some(id) = ids.free.pop_front() {
        return id;
    }
    if ids.next >= STREAM_ALLOC_END {
        panic!("Web Streams handle id band exhausted: {BAND} ids live");
    }
    ids.next += 1;
    ids.next - 1
}

/// The id of the record a boxed or raw word names: a controller or a BYOB
/// request is its stream's id with a bit set.
fn record_id(bits: u64) -> Option<usize> {
    let id = match bits >> 48 {
        0xfff9 | 0x7ffd => (bits & 0x0000_FFFF_FFFF_FFFF) as usize,
        0 => bits as usize,
        _ => return None,
    };
    (STREAM_HANDLE_ID_START..STREAM_HANDLE_ID_END)
        .contains(&id)
        .then_some(id & !(STREAM_CONTROLLER_BIT | STREAM_BYOB_REQUEST_BIT))
}

/// Keep `id` through every trace until the handle is dropped: for a frame that
/// needs the record after a call that runs JS.
pub(super) fn pin(
    scope: &perry_runtime::gc::RuntimeHandleScope,
    id: usize,
) -> perry_runtime::gc::RuntimeHandle<'_> {
    if (STREAM_HANDLE_ID_START..STREAM_HANDLE_ID_END).contains(&id) {
        scope.root_nanbox_f64(stream_value(id))
    } else {
        scope.root_nanbox_u64(super::TAG_UNDEFINED)
    }
}

extern "C" fn phase(phase: u32) {
    #[cfg(feature = "web-fetch")]
    crate::fetch::lifecycle::phase(phase);
    match phase {
        0 => with_epoch(|epoch| {
            epoch.current += 1;
            epoch.judged_from = Some(epoch.young_since);
            epoch.young_since = epoch.current;
            epoch.births = 0;
        }),
        1 => finish_full_trace(),
        _ => {
            // Aborted: nothing was proven dead, and what was young stays young.
            let _ = EPOCH.try_with(|cell| {
                let mut epoch = cell.get();
                epoch.young_since = epoch.judged_from.take().unwrap_or(epoch.young_since);
                cell.set(epoch);
            });
        }
    }
}

fn finish_full_trace() {
    let epoch = EPOCH.with(Cell::get);
    let kept = Cell::new(0);
    let dead = state::ids_where(|record| {
        let dead = record.is_dead(&epoch);
        // A record that is only young was not judged: it is no growth of what lives.
        kept.set(kept.get() + usize::from(!dead && !record.is_root(&epoch)));
        dead
    });
    state::evict(&dead);
    let kept = kept.get();
    with_epoch(|epoch| {
        epoch.judged_from = None;
        // Ask again before the survivors and the new ones fill the band.
        epoch.trigger_at = MIN_TRIGGER
            .max(kept)
            .min(BAND.saturating_sub(kept) / 2)
            .max(MIN_TRIGGER / 4);
    });
    IDALLOC.lock().unwrap().free.extend(dead);
}

/// The JS values of a record, collected under its table's lock and marked
/// after it: marking re-enters [`observe`].
#[derive(Default)]
struct Edges(Vec<u64>);

impl StreamRootVisitor for Edges {
    fn visit_i64_slot(&mut self, slot: &mut i64) {
        if *slot != 0 {
            self.0
                .push(perry_runtime::value::js_nanbox_pointer(*slot).to_bits());
        }
    }
    fn visit_raw_mut_ptr_slot<T>(&mut self, slot: &mut *mut T) {
        self.visit_i64_slot(&mut (*slot as i64));
    }
    fn visit_nanbox_u64_slot(&mut self, slot: &mut u64) {
        self.0.push(*slot);
    }
}

extern "C" fn observe(bits: u64, mark: Mark, ctx: *mut c_void) -> bool {
    let Some(id) = record_id(bits) else {
        #[cfg(feature = "web-fetch")]
        return crate::fetch::lifecycle::observe(bits, mark, ctx);
        #[cfg(not(feature = "web-fetch"))]
        return false;
    };
    let epoch = EPOCH.with(Cell::get);
    let mut edges = Edges::default();
    state::trace_one(id, &mut edges, |record| record.reach(&epoch));
    for edge in edges.0 {
        mark(edge, ctx);
    }
    // No heap object lies in the band, whether or not a record has the id.
    true
}

/// The verdict of the running trace on a weak key: false exactly for the ids
/// [`finish_full_trace`] releases, so no weak entry outlives its id.
extern "C" fn is_live(bits: u64) -> bool {
    let Some(id) = record_id(bits) else {
        #[cfg(feature = "web-fetch")]
        return crate::fetch::lifecycle::is_live(bits);
        #[cfg(not(feature = "web-fetch"))]
        return true;
    };
    let epoch = EPOCH.with(Cell::get);
    !state::ask(id, |record| record.is_dead(&epoch))
}

/// The roots of a full trace: what the ids that a Rust frame may hold name. The
/// frame can store into a record after a word reached it, so its values are
/// visited again here, at the end of the trace too.
pub(super) fn visit_held_ids<V: StreamRootVisitor>(visitor: &mut V) {
    let epoch = EPOCH.with(Cell::get);
    for id in state::ids_where(|record| record.is_root(&epoch)) {
        let mut edges = Edges::default();
        state::trace_one(id, &mut edges, |record| {
            record.reach(&epoch);
            true
        });
        for mut edge in edges.0 {
            visitor.visit_nanbox_u64_slot(&mut edge);
        }
    }
}
