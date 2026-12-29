//! Version-3 host capability: main's object-owned conditional weak storage
//! and the weak slots of WeakRef / FinalizationRegistry records.
//! cppgc owns ephemeron reachability; Rust only enumerates and unlinks entries.
//! No weak key is added to a strong root registry or standalone mark worklist.
use super::*;
use crate::weakref::storage::WeakStorage;

#[repr(C)]
pub struct PerryEphemeronV2 {
    pub key_candidate: usize,
    pub value_candidate: usize,
    pub key_kind: u32,
    pub reserved: u32,
}
type EphemeronEmit = unsafe extern "C" fn(*mut c_void, *const PerryEphemeronV2);
const _: () =
    assert!(std::mem::size_of::<PerryEphemeronV2>() == 2 * std::mem::size_of::<usize>() + 8);
const _: () =
    assert!(std::mem::offset_of!(PerryEphemeronV2, key_kind) == 2 * std::mem::size_of::<usize>());
const _: () = assert!(std::mem::align_of::<PerryEphemeronV2>() == std::mem::align_of::<usize>());

enum WeakKey {
    Managed(usize),
    Permanent,
}

/// An immortal weak key: an image cell (realm or CTEVAL program image, a range
/// test with no load) or an existing named immortal symbol. It is live by
/// construction, so every weak decision answers Live for it before the host
/// is asked anything, and nothing is registered with the host for it.
pub(crate) fn immortal_weak_key(address: usize) -> bool {
    image_weak_key(address) || crate::symbol::is_permanent_weak_symbol_key(address)
}

fn image_weak_key(address: usize) -> bool {
    #[cfg(test)]
    if IMMORTAL_KEY_SABOTAGE.with(Cell::get) != 0 {
        return false;
    }
    super::super::image_cells::is_image_cell(address)
}

#[cfg(test)]
crate::perry_thread_local! {
    /// Test knockout: 1 = an image cell is not an immortal key (base: refused
    /// at admission); 2 = it is classified as a host key (the weak pass asks
    /// the host, which cannot attribute it: protocol stop).
    pub(crate) static IMMORTAL_KEY_SABOTAGE: Cell<u8> = const { Cell::new(0) };
}

/// Only exact host ownership or an immortal key proves a key. The image
/// range test comes first: an image cell is never host memory. Class
/// functions are pointers (P3 B4b: no 0x7FFE class immediates), so they are
/// host-owned and collectible like any closure.
fn key_kind(bits: u64) -> Option<WeakKey> {
    match bits & crate::value::TAG_MASK {
        crate::value::POINTER_TAG => {
            let address = (bits & crate::value::POINTER_MASK) as usize;
            #[cfg(test)]
            if IMMORTAL_KEY_SABOTAGE.with(Cell::get) == 2
                && super::super::image_cells::is_image_cell(address)
            {
                return Some(WeakKey::Managed(address));
            }
            if image_weak_key(address) {
                Some(WeakKey::Permanent)
            } else if host_owns_payload(address) {
                Some(WeakKey::Managed(address))
            } else if crate::symbol::is_permanent_weak_symbol_key(address) {
                Some(WeakKey::Permanent)
            } else {
                None
            }
        }
        _ => None,
    }
}

pub(crate) fn host_weak_key_is_valid(bits: u64) -> bool {
    if !host_weak_collections_enabled() {
        return false;
    }
    // This mutator-only validation preserves Symbol.for rejection for every
    // key, an image symbol or an internally constructed registered managed
    // symbol included. The trace and weak pass do not read a key header
    // before final liveness.
    key_kind(bits).is_some()
        && !crate::symbol::value_is_global_registered_symbol(f64::from_bits(bits))
}

fn active_epoch() -> bool {
    host_weak_collections_enabled()
        && PHASE.with(Cell::get) == 1
        && super::super::full_trace::full_trace_active()
        && STATE.with(|s| s.query.get()).is_none()
}

/// Establish table ownership and bounds before touching any entry/bucket.
/// The payload is stable during the admitted atomic collection.
unsafe fn table(payload: *mut u8) -> Option<*mut WeakStorage> {
    if payload.is_null() || !host_owns_payload(payload as usize) {
        return None;
    }
    let header = &*header_from_user_ptr(payload);
    if header.obj_type != GC_TYPE_WEAK_STORAGE
        || header.gc_flags & GC_FLAG_FORWARDED != 0
        || (header.size as usize) < GC_HEADER_SIZE + std::mem::size_of::<WeakStorage>()
    {
        return None;
    }
    let table = payload.cast::<WeakStorage>();
    let capacity = (*table).capacity;
    let bytes = (capacity as usize)
        .checked_mul(crate::weakref::storage::BYTES_PER_SLOT)?
        .checked_add(std::mem::size_of::<WeakStorage>())?;
    (capacity >= 4
        && capacity.is_power_of_two()
        && (*table).len <= capacity
        && bytes <= header.size as usize - GC_HEADER_SIZE)
        .then_some(table)
}

/// A WeakRef, finalization record or registry: its weak slots are kind-1
/// records with no value (an immortal symbol never dies: no record), every
/// other traced word a kind-2 strong record. The registry has no weak slot;
/// it is enumerated so its clear pass queues cleanup after the fixed point.
unsafe fn visit_weak_holder(header: *mut GcHeader, context: *mut c_void, emit: EphemeronEmit) {
    visit_gc_rewrite_slots::<false>(header, |slot| {
        let bits = slot.read();
        reject_handle(bits);
        let (key_candidate, value_candidate, key_kind) =
            if crate::weakref::is_weak_target_trace_slot(header, slot.slot) {
                match key_kind(bits) {
                    Some(WeakKey::Managed(address)) => (address, 0, 1),
                    _ => return,
                }
            } else {
                match decode_root_word(bits) {
                    Some(word) => (0, word.addr(), 2),
                    None => return,
                }
            };
        let record = PerryEphemeronV2 {
            key_candidate,
            value_candidate,
            key_kind,
            reserved: 0,
        };
        emit(context, &record);
    });
}

/// 0: ordinary object, 1: enumerated storage (including empty) or weak
/// holder, 2: invalid.
/// Each emitted record lives only until its synchronous callback returns.
/// # Safety
/// `payload` is a host allocation; callback/context obey the synchronous ABI.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_gc_visit_weak_collection_v2(
    payload: *mut u8,
    context: *mut c_void,
    emit: Option<EphemeronEmit>,
) -> u32 {
    if !active_epoch() || payload.is_null() || !host_owns_payload(payload as usize) {
        return 2;
    }
    let header = header_from_user_ptr(payload);
    if (*header).gc_flags & GC_FLAG_FORWARDED != 0 {
        return 0;
    }
    if (*header).obj_type != GC_TYPE_WEAK_STORAGE {
        if !crate::weakref::host_holders::is_host_weak_holder(header) {
            return 0;
        }
        let Some(emit) = emit else {
            return 2;
        };
        visit_weak_holder(header, context, emit);
        return 1;
    }
    let (Some(emit), Some(table)) = (emit, table(payload)) else {
        return 2;
    };
    for index in 0..(*table).len {
        let entry = (*table).entries().add(index as usize);
        let key = (*entry).key;
        if key == crate::value::TAG_UNDEFINED {
            continue;
        }
        let Some(key) = key_kind(key) else {
            return 2;
        };
        let value = (*entry).value;
        reject_handle(value);
        let (key_candidate, key_kind) = match key {
            WeakKey::Managed(address) => (address, 1),
            WeakKey::Permanent => (0, 2),
        };
        let record = PerryEphemeronV2 {
            key_candidate,
            value_candidate: decode_nanboxed_root_word(value).map_or(0, |word| word.addr()),
            key_kind,
            reserved: 0,
        };
        emit(context, &record);
    }
    1
}

crate::perry_thread_local! {
    /// Advances whenever a collection unlinks a dead weak key on this thread.
    static WEAK_CLEARED_EPOCH: Cell<u64> = const { Cell::new(0) };
}

/// The host's FinalizationRegistry cleanup job runs only when a collection
/// cleared weak entries since its last run (this value changed).
#[unsafe(no_mangle)]
pub extern "C" fn perry_gc_weak_entries_cleared_epoch_v1() -> u64 {
    WEAK_CLEARED_EPOCH.with(Cell::get)
}

/// Clear dead keys only after cppgc's ephemeron fixed point, before ABI3
/// post-trace completes and before any finalizer. Unknown is a protocol error,
/// never a header attribution or a silently strong key.
/// # Safety
/// `removed` is writable/aligned; query is synchronous and may not reenter JS,
/// allocate managed objects, mutate the table, or retain callback state.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_gc_clear_dead_weak_collection_v2(
    payload: *mut u8,
    context: *mut c_void,
    query: Option<LivenessQuery>,
    removed: *mut u32,
) -> u32 {
    if removed.is_null() || !(removed as usize).is_multiple_of(std::mem::align_of::<u32>()) {
        return 2;
    }
    removed.write(0);
    if !active_epoch() || TRACING.with(Cell::get) {
        return 2;
    }
    let Some(query) = query else {
        return 2;
    };
    if payload.is_null()
        || !host_owns_payload(payload as usize)
        || query(context, payload as usize) != 1
    {
        return 2;
    }
    let header = header_from_user_ptr(payload);
    if (*header).gc_flags & GC_FLAG_FORWARDED != 0 {
        return 2;
    }
    if crate::weakref::host_holders::is_host_weak_holder(header) {
        let alive = |address: usize| query(context, address);
        let Some(cleared) = crate::weakref::host_holders::clear_dead_slots(header, &alive) else {
            return 2;
        };
        *removed = cleared;
        if cleared != 0 {
            WEAK_CLEARED_EPOCH.with(|epoch| epoch.set(epoch.get().wrapping_add(1)));
        }
        return 1;
    }
    let Some(table) = table(payload) else {
        return 2;
    };
    for index in 0..(*table).len {
        let key = (*(*table).entries().add(index as usize)).key;
        if key == crate::value::TAG_UNDEFINED {
            continue;
        }
        match key_kind(key) {
            Some(WeakKey::Permanent) => {}
            Some(WeakKey::Managed(address)) => match query(context, address) {
                1 => {}
                2 => {
                    (*table).remove(index);
                    *removed += 1;
                    WEAK_CLEARED_EPOCH.with(|epoch| epoch.set(epoch.get().wrapping_add(1)));
                }
                _ => return 2,
            },
            None => return 2,
        }
    }
    1
}

#[cfg(test)]
#[path = "external_weak_tests.rs"]
mod tests;
