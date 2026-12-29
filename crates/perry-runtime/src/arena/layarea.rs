//! Young objects in separate areas per layout, behind a compile-time switch
//! that is off by default.
//!
//! A layout area is a chunk carved out of the ordinary Eden bump space (the
//! shared `InlineArenaState`). Compiled code built with `PERRY_EXP_LAYAREA=1`
//! bumps a fixed-layout birth in `PERRY_LAYAREA_STATES[idx]` with the same
//! instruction sequence it uses on the shared state (`=2`: every site uses
//! index 0). Everything else (headers, collector, roots, accounting) is
//! unchanged.
use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

pub(crate) const LAYAREA_STATES: usize = 4096;
/// Cells above this size never get a chunk (codegen applies the same bound).
const SMALL_MAX: usize = 1024;
/// An unused, inert GC type row: walkers skip the cell by its size.
const FILLER_TYPE: u8 = 0x7d;
/// GcHeader { obj_type: FILLER, gc_flags: ARENA, size: 8 }.
const FILLER_WORD: u64 = FILLER_TYPE as u64 | (0x02 << 8) | (8u64 << 32);
const PAGE: usize = 4096;

#[inline(always)]
fn filler(size: usize) -> u64 {
    FILLER_TYPE as u64 | (0x02 << 8) | ((size as u64) << 32)
}

#[repr(C)]
pub struct LayState {
    data: *mut u8,
    offset: usize,
    limit: usize,
    next: *mut LayState,
    /// Mode L: the next chunk size. Modes K/P: bytes bumped in the previous epoch.
    aux: u32,
    linked: u32,
    blocks: u32,
    /// Bytes bumped since the last epoch boundary (closed chunks only).
    epoch_used: u32,
    block_bytes: u64,
    used_bytes: u64,
    /// To 64 bytes at either pointer width (empty with 64-bit pointers).
    _pad: [u8; 32 - 4 * std::mem::size_of::<usize>()],
}
const _: () = assert!(std::mem::size_of::<LayState>() == 64);
const _: () = assert!(std::mem::offset_of!(LayState, offset) == std::mem::size_of::<usize>());
const _: () = assert!(std::mem::offset_of!(LayState, limit) == 2 * std::mem::size_of::<usize>());

const EMPTY: LayState = LayState {
    data: std::ptr::null_mut(),
    offset: 0,
    limit: 0,
    next: std::ptr::null_mut(),
    aux: 0,
    linked: 0,
    blocks: 0,
    epoch_used: 0,
    block_bytes: 0,
    used_bytes: 0,
    _pad: [0; 32 - 4 * std::mem::size_of::<usize>()],
};

#[repr(transparent)]
pub struct LayStates(UnsafeCell<[LayState; LAYAREA_STATES]>);

#[unsafe(no_mangle)]
#[thread_local]
pub static PERRY_LAYAREA_STATES: LayStates = LayStates(UnsafeCell::new([EMPTY; LAYAREA_STATES]));

#[repr(C)]
struct Misc {
    /// Every state that ever held a chunk (permanent list).
    head: *mut LayState,
    /// States that hold a chunk now.
    open: u64,
    epochs: u64,
    retire_events: u64,
    retire_nonempty: u64,
    retire_states: u64,
    retire_tail_sum: u64,
    retire_tail_max_event: u64,
    refill_tail: u64,
    late_drops: u64,
    late_states: u64,
    fallbacks: u64,
    obj_fallbacks: u64,
    slow_calls: u64,
    refill_calls: u64,
    refill_no_room: u64,
    chunks_bump: u64,
    chunks_body: u64,
    pad_bytes: u64,
    sample_keeps: u64,
    keep_syncs: u64,
}

#[repr(transparent)]
struct MiscCell(UnsafeCell<Misc>);

#[thread_local]
static MISC: MiscCell = MiscCell(UnsafeCell::new(Misc {
    head: std::ptr::null_mut(),
    open: 0,
    epochs: 0,
    retire_events: 0,
    retire_nonempty: 0,
    retire_states: 0,
    retire_tail_sum: 0,
    retire_tail_max_event: 0,
    refill_tail: 0,
    late_drops: 0,
    late_states: 0,
    fallbacks: 0,
    obj_fallbacks: 0,
    slow_calls: 0,
    refill_calls: 0,
    refill_no_room: 0,
    chunks_bump: 0,
    chunks_body: 0,
    pad_bytes: 0,
    sample_keeps: 0,
    keep_syncs: 0,
}));

const MODE_L: usize = 0;
const MODE_K: usize = 1;
const MODE_P: usize = 2;
static MODE: AtomicUsize = AtomicUsize::new(MODE_L);
static MODE_CHAR: AtomicUsize = AtomicUsize::new(b'L' as usize);
static PREFILL: AtomicBool = AtomicBool::new(true);
static FIRST: AtomicUsize = AtomicUsize::new(4096);
static MAX: AtomicUsize = AtomicUsize::new(8192);
static STAT: AtomicBool = AtomicBool::new(false);
/// Areas stay open across an accounting sample (every arm but L and N).
static KEEP_ON_SAMPLE: AtomicBool = AtomicBool::new(false);
/// A demand-sized area is at most this large.
const AREA_MAX: usize = 512 * 1024;

/// The sync of `gc::allocation_pacing::sample_arena`: byte totals only.
#[inline]
pub(crate) fn sync_for_sample() {
    if KEEP_ON_SAMPLE.load(Ordering::Relaxed) {
        unsafe { (*misc()).sample_keeps += 1 };
        super::inline::sync_inline_arena_state_keep_areas();
    } else {
        super::sync_inline_arena_state();
    }
}

#[inline]
pub(super) fn note_keep_sync() {
    unsafe { (*misc()).keep_syncs += 1 };
}

fn env_bytes(name: &str, default: usize) -> usize {
    let v = std::env::var(name)
        .ok()
        .and_then(|s| s.trim().parse::<usize>().ok())
        .unwrap_or(default);
    v.clamp(64, 1 << 20) & !7
}

/// Called once from `gc_init`.
pub(crate) fn init_from_env() {
    let code = std::env::var("PERRY_EXP_LAYAREA_MODE")
        .ok()
        .and_then(|s| s.bytes().next())
        .unwrap_or(b'L');
    let (mode, first, max, prefill) = match code {
        b'K' => (MODE_K, 256, 65536, true),
        b'J' => (MODE_K, 256, 65536, false),
        b'P' => (MODE_P, 4096, 65536, true),
        b'O' => (MODE_P, 4096, 65536, false),
        b'N' => (MODE_L, 4096, 8192, false),
        b'B' => (MODE_L, 65536, 65536, true),
        _ => (MODE_L, 4096, 8192, true),
    };
    let mut first = env_bytes("PERRY_EXP_LAYAREA_FIRST", first);
    let mut max = env_bytes("PERRY_EXP_LAYAREA_MAX", max).max(first);
    if mode == MODE_P {
        first = (first + PAGE - 1) & !(PAGE - 1);
        max = (max + PAGE - 1) & !(PAGE - 1);
    }
    let prefill = match std::env::var("PERRY_EXP_LAYAREA_PREFILL").ok().as_deref() {
        Some("0") => false,
        Some("1") => true,
        _ => prefill,
    };
    KEEP_ON_SAMPLE.store(!matches!(code, b'L' | b'N'), Ordering::Relaxed);
    MODE.store(mode, Ordering::Relaxed);
    MODE_CHAR.store(code as usize, Ordering::Relaxed);
    PREFILL.store(prefill, Ordering::Relaxed);
    FIRST.store(first, Ordering::Relaxed);
    MAX.store(max, Ordering::Relaxed);
    STAT.store(
        std::env::var_os("PERRY_EXP_LAYAREA_STAT").is_some(),
        Ordering::Relaxed,
    );
    assert!(
        crate::gc::gc_type_info(FILLER_TYPE).is_none(),
        "layarea filler type is a live GC type"
    );
}

#[inline(always)]
fn misc() -> *mut Misc {
    MISC.0.get()
}

#[inline(always)]
pub(super) fn owns(state: *const u8) -> bool {
    let base = PERRY_LAYAREA_STATES.0.get() as usize;
    let addr = state as usize;
    addr >= base && addr < base + LAYAREA_STATES * std::mem::size_of::<LayState>()
}

/// End the state's chunk: count what was bumped, return the unused tail.
#[inline]
unsafe fn close(st: &mut LayState) -> u64 {
    if st.limit == 0 {
        return 0;
    }
    let tail = st.limit - st.offset;
    if tail != 0 && !PREFILL.load(Ordering::Relaxed) {
        // Not prefilled: the unused tail becomes one inert cell.
        // GC_STORE_AUDIT(INIT): allocator filler in chunk space no cell occupies; no reference is overwritten.
        (st.data.add(st.offset) as *mut u64).write(filler(tail));
    }
    st.used_bytes += st.offset as u64;
    st.epoch_used = st.epoch_used.saturating_add(st.offset as u32);
    st.offset = 0;
    st.limit = 0;
    (*misc()).open -= 1;
    tail as u64
}

#[inline]
unsafe fn install(st: &mut LayState, ptr: *mut u8, chunk: usize) {
    if PREFILL.load(Ordering::Relaxed) {
        // Every suffix of the chunk parses: 8-byte inert cells.
        std::slice::from_raw_parts_mut(ptr as *mut u64, chunk / 8).fill(FILLER_WORD);
    } else {
        // GC_STORE_AUDIT(INIT): allocator filler at the head of a chunk just taken; no cell exists there yet.
        (ptr as *mut u64).write(filler(chunk));
    }
    st.data = ptr;
    st.offset = 0;
    st.limit = chunk;
    st.blocks += 1;
    st.block_bytes += chunk as u64;
    let m = &mut *misc();
    m.open += 1;
    if MODE.load(Ordering::Relaxed) == MODE_L {
        st.aux = (chunk.max(FIRST.load(Ordering::Relaxed) / 2) * 2).min(MAX.load(Ordering::Relaxed))
            as u32;
    }
    if st.linked == 0 {
        st.linked = 1;
        st.next = m.head;
        m.head = st;
    }
}

/// The size the state's next area should have.
#[inline]
fn desired(st: &LayState, mode: usize) -> usize {
    let first = FIRST.load(Ordering::Relaxed);
    if mode == MODE_L {
        return (st.aux as usize).max(first);
    }
    let used = st.epoch_used as usize;
    let rem = (st.aux as usize).saturating_sub(used);
    let t = if rem != 0 {
        rem.max(first).min(AREA_MAX)
    } else {
        (used / 4).clamp(first, MAX.load(Ordering::Relaxed))
    };
    if mode == MODE_P {
        (t + PAGE - 1) & !(PAGE - 1)
    } else {
        (t + 7) & !7
    }
}

/// Carve a chunk by bumping the shared Eden cursor. Never collects.
#[inline]
unsafe fn carve_no_collect(st: &mut LayState, size: usize) -> bool {
    if size > SMALL_MAX
        || crate::snap_census::inline_bump_closed()
        || !super::alloc_sample::runtime_bump_permitted()
    {
        return false;
    }
    let shared = &mut *super::hot_inline_state();
    if shared.data.is_null() {
        return false;
    }
    let mode = MODE.load(Ordering::Relaxed);
    // A K area holds at least the cell that asked (first = 256 < cell <= 1024).
    let target = desired(st, mode).max((size + 7) & !7);
    let off = (shared.offset + 7) & !7;
    if off > shared.size {
        return false;
    }
    let room = (shared.size - off) & !7;
    // An area never takes more than half of what the block has left (so one
    // large layout cannot close the block for all others), until the end.
    let target = if target > room && room > 2 * PAGE {
        (room / 2) & !(PAGE - 1)
    } else {
        target
    };
    let mut pad = 0usize;
    let chunk;
    if mode == MODE_P {
        pad = (shared.data as usize + off).wrapping_neg() & (PAGE - 1);
        if room < pad + PAGE {
            return false;
        }
        chunk = target.min((room - pad) & !(PAGE - 1));
    } else {
        let first = FIRST.load(Ordering::Relaxed);
        chunk = if target <= room {
            target
        } else if mode == MODE_L && first <= room {
            first
        } else {
            // The end of the block (or of the permitted bump): take what is left,
            // so the next refusal opens a fresh block instead of a run of slow births.
            room
        };
        if chunk < size.max(64) {
            return false;
        }
    }
    let base = shared.data.add(off);
    if pad != 0 {
        std::slice::from_raw_parts_mut(base as *mut u64, pad / 8).fill(FILLER_WORD);
        (*misc()).pad_bytes += pad as u64;
    }
    shared.offset = off + pad + chunk;
    (*misc()).chunks_bump += 1;
    install(st, base.add(pad), chunk);
    true
}

/// `js_inline_arena_slow_alloc` for a layout state: the cell is the first one
/// of a fresh chunk. May collect (through the original body on the shared
/// state) when the current block has no room for the chunk.
pub(super) unsafe fn slow_alloc(state: *mut LayState, size: usize, align: usize) -> *mut u8 {
    let st = &mut *state;
    let m = misc();
    (*m).slow_calls += 1;
    if st.limit != 0 && st.offset + size <= st.limit && align <= 8 {
        let ptr = st.data.add(st.offset);
        st.offset += size;
        return ptr;
    }
    (*m).refill_tail += close(st);
    if size <= SMALL_MAX && align <= 8 && size % 8 == 0 && !crate::snap_census::inline_bump_closed()
    {
        if carve_no_collect(st, size) {
            st.offset = size;
            return st.data;
        }
        if MODE.load(Ordering::Relaxed) != MODE_L {
            // K/P: this one cell goes to the shared state through the original
            // slow path (GC trigger, fresh block); the next birth carves again.
            (*m).obj_fallbacks += 1;
            return super::inline::slow_alloc_shared(size, align);
        }
        let chunk = desired(st, MODE_L);
        // The original slow path on the shared state: GC trigger, fresh block,
        // quantum trip. A collection in here retires every state (this one is
        // closed already).
        let ptr = super::inline::slow_alloc_shared(chunk, 8);
        let st = &mut *state;
        (*m).chunks_body += 1;
        install(st, ptr, chunk);
        st.offset = size;
        return ptr;
    }
    (*m).fallbacks += 1;
    super::inline::slow_alloc_shared(size, align)
}

/// The slow arm of a fixed-layout site whose runtime birth stays its slow
/// path: give the state a chunk for the births that follow. Never collects,
/// never allocates the cell itself.
#[unsafe(no_mangle)]
pub extern "C" fn js_layarea_refill(state: *mut LayState, size: usize) {
    // The refill entry of generated code. `state` is a class
    // state of the page heap; it gets its next free run unless a collection
    // is owed first.
    if let Some(id) = crate::pheap::state_index(state as *const u8) {
        // The emitted arm tries again after this call.
        // The run is opened only while the trigger's published "nothing is
        // due" holds; otherwise the state stays closed and the runtime birth
        // runs the ladder (`small_collecting`), as a full block did.
        if !crate::pheap::next_run_of_page(id) && crate::gc::birth_trigger_quiet() {
            crate::pheap::refill_quiet(id);
        }
        return;
    }
    unsafe {
        if !owns(state as *const u8) {
            return;
        }
        let st = &mut *state;
        let m = misc();
        (*m).refill_calls += 1;
        if st.limit != 0 && st.offset + size <= st.limit {
            return;
        }
        (*m).refill_tail += close(st);
        if !carve_no_collect(st, size) {
            (*m).refill_no_room += 1;
        }
    }
}

/// Close every open chunk. Returns (tail bytes, states that were open).
#[inline]
unsafe fn close_all(m: &mut Misc) -> (u64, u64) {
    let mode_l = MODE.load(Ordering::Relaxed) == MODE_L;
    let mut p = m.head;
    let mut sum = 0u64;
    let mut open = 0u64;
    while !p.is_null() {
        let st = &mut *p;
        if st.limit != 0 {
            open += 1;
            sum += close(st);
        }
        if mode_l {
            st.aux = 0;
        }
        p = st.next;
    }
    (sum, open)
}

/// No state keeps a chunk: before a walk, a reset, a collection, a birth
/// color change. One thread-local load when no state holds a chunk.
#[inline]
pub(crate) fn retire_all() {
    unsafe {
        let m = &mut *misc();
        if m.open == 0 {
            return;
        }
        m.retire_events += 1;
        let (sum, open) = close_all(m);
        if open != 0 {
            m.retire_nonempty += 1;
        }
        m.retire_states += open;
        m.retire_tail_sum += sum;
        m.retire_tail_max_event = m.retire_tail_max_event.max(sum);
    }
}

/// A place that re-points the shared state after a reset: the nursery epoch
/// ends. A state that still held a chunk here was missed by the sync before
/// the reset: counted, must stay 0. Modes K/P: what a layout bumped in the
/// epoch that ended is the size of its first area in the next one.
#[inline]
pub(crate) fn epoch_end() {
    unsafe {
        let m = &mut *misc();
        m.epochs += 1;
        if m.open != 0 {
            let (sum, open) = close_all(m);
            m.late_drops += 1;
            m.late_states += open;
            m.retire_tail_sum += sum;
        }
        if MODE.load(Ordering::Relaxed) != MODE_L {
            let mut p = m.head;
            while !p.is_null() {
                let st = &mut *p;
                st.aux = st.epoch_used;
                st.epoch_used = 0;
                p = st.next;
            }
        }
    }
}

/// `PERRY_EXP_MIP_VERIFY`: after a young collection no layout state
/// may hold an area outside the young generation (a promoted block).
pub(crate) fn mip_verify_states() {
    unsafe {
        let m = &*misc();
        let mut p = m.head;
        while !p.is_null() {
            let st = &*p;
            if st.limit != 0 {
                let lo = st.data as usize + st.offset.min(st.limit - 1);
                let hi = st.data as usize + st.limit - 1;
                for a in [lo, hi] {
                    if super::classify_heap_generation(a) != super::HeapGeneration::Nursery {
                        eprintln!(
                            "[mip-verify] FATAL: layout state {:p} holds area 0x{:x}..0x{:x} outside the young generation",
                            p, lo, hi
                        );
                        std::process::abort();
                    }
                }
            }
            p = st.next;
        }
    }
}

/// `PERRY_EXP_LAYAREA_STAT=1`: counters of this thread, at main-thread exit.
pub(crate) fn report_at_exit() {
    if !STAT.load(Ordering::Relaxed) || !crate::native_handle::is_main_thread_or_unrecorded() {
        return;
    }
    super::sync_inline_arena_state();
    unsafe {
        let m = &*misc();
        let states = &*PERRY_LAYAREA_STATES.0.get();
        let (mut used_states, mut chunks, mut chunk_bytes, mut used) = (0u64, 0u64, 0u64, 0u64);
        for st in states.iter() {
            if st.blocks != 0 {
                used_states += 1;
                chunks += st.blocks as u64;
                chunk_bytes += st.block_bytes;
                used += st.used_bytes;
            }
        }
        let eden = (*super::hot_arena()).allocated_bytes as u64;
        eprintln!(
            "[layarea] mode={} prefill={} first={} max={} states_used={} chunks={} chunk_bytes={} layout_bumped_bytes={} eden_allocated_bytes={} shared_bytes={} chunks_bump={} chunks_body={} pad_bytes={} epochs={} sample_keeps={}",
            MODE_CHAR.load(Ordering::Relaxed) as u8 as char,
            PREFILL.load(Ordering::Relaxed) as u8,
            FIRST.load(Ordering::Relaxed),
            MAX.load(Ordering::Relaxed),
            used_states,
            chunks,
            chunk_bytes,
            used,
            eden,
            eden.saturating_sub(chunk_bytes),
            m.chunks_bump,
            m.chunks_body,
            m.pad_bytes,
            m.epochs,
            m.sample_keeps,
        );
        eprintln!(
            "[layarea] retire_events={} retire_with_open={} retired_open_states={} tail_at_retire_sum={} tail_at_retire_max_event={} tail_at_refill_sum={} late_drops={} late_states={} fallbacks={} obj_fallbacks={} mixed_size_events=0 slow_calls={} refill_calls={} refill_no_room={}",
            m.retire_events,
            m.retire_nonempty,
            m.retire_states,
            m.retire_tail_sum,
            m.retire_tail_max_event,
            m.refill_tail,
            m.late_drops,
            m.late_states,
            m.fallbacks,
            m.obj_fallbacks,
            m.slow_calls,
            m.refill_calls,
            m.refill_no_room,
        );
        if std::env::var_os("PERRY_EXP_LAYAREA_STAT_STATES").is_some() {
            for (i, st) in states.iter().enumerate() {
                if st.blocks != 0 {
                    eprintln!(
                        "[layarea-l] idx={} chunks={} chunk_bytes={} bumped={}",
                        i, st.blocks, st.block_bytes, st.used_bytes
                    );
                }
            }
        }
    }
}
