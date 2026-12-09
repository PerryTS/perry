//! Mutator-only Array growth preserves one logical identity across stable
//! cppgc allocations. No collector relocation or general realloc admission.
use super::*;
#[repr(C)]
#[derive(Clone, Copy)]
pub struct HostArrayGrowthV1 {
    pub version: u32,
    pub size: u32,
    pub transfer: Option<unsafe extern "C" fn(usize, usize) -> u32>,
    pub identity: Option<unsafe extern "C" fn(usize) -> usize>,
}
#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(std::mem::size_of::<HostArrayGrowthV1>() == 24);
    assert!(std::mem::align_of::<HostArrayGrowthV1>() == 8);
    assert!(std::mem::offset_of!(HostArrayGrowthV1, transfer) == 8);
    assert!(std::mem::offset_of!(HostArrayGrowthV1, identity) == 16);
};
thread_local! {static ARRAY_GROWTH:Cell<Option<HostArrayGrowthV1>>=const{Cell::new(None)};}
fn mutator() -> bool {
    !TRACING.with(Cell::get)
        && PHASE.with(Cell::get) != 1
        && STATE.with(|s| s.query.get()).is_none()
}
pub(super) fn reset() {
    ARRAY_GROWTH.with(|slot| slot.set(None));
}
/// Copy code pointers only. 1 installed/same callback pair, 0 invalid/replaced.
/// A successful transfer must preserve creation metadata, trace the old source
/// from the new allocation, and retain both while either alias is live. Identity
/// returns the exact oldest owned Array source; 0 denotes invalid state.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_gc_set_host_array_growth_v1(table: *const HostArrayGrowthV1) -> u32 {
    if !host_active()
        || !mutator()
        || table.is_null()
        || (table as usize) % std::mem::align_of::<HostArrayGrowthV1>() != 0
    {
        return 0;
    }
    let table = table.read();
    if table.version != 1
        || table.size as usize != std::mem::size_of::<HostArrayGrowthV1>()
        || table.transfer.is_none()
        || table.identity.is_none()
    {
        return 0;
    }
    ARRAY_GROWTH.with(|slot| {
        if let Some(old) = slot.get() {
            return u32::from(
                old.transfer.unwrap() as usize == table.transfer.unwrap() as usize
                    && old.identity.unwrap() as usize == table.identity.unwrap() as usize,
            );
        }
        slot.set(Some(table));
        1
    })
}
unsafe fn array_header(address: usize) -> Option<std::ptr::NonNull<GcHeader>> {
    host_header(address).filter(|header| {
        let h = header.as_ref();
        h.obj_type == GC_TYPE_ARRAY
            && h.size as usize >= GC_HEADER_SIZE + std::mem::size_of::<crate::array::ArrayHeader>()
    })
}
/// This preflight precedes fresh allocation and all upstream layout transfers.
pub(crate) fn host_array_growth_prepare(source: usize) {
    if !host_active() {
        return;
    }
    assert!(mutator(), "Array growth during host tracing");
    assert!(
        ARRAY_GROWTH.with(Cell::get).is_some(),
        "host Array growth requires the logical-alias metadata capability"
    );
    let source =
        unsafe { array_header(source) }.expect("Array growth source is not an exact owned Array");
    assert_eq!(
        unsafe { source.as_ref().gc_flags } & GC_FLAG_FORWARDED,
        0,
        "Array growth source was not resolved"
    );
}
/// Called after the replacement payload/header is valid and before installing
/// the old forwarding word. The callback may not allocate, collect or run JS.
pub(crate) unsafe fn host_array_growth_transfer(source: usize, target: usize) {
    if !host_active() {
        return;
    }
    host_array_growth_prepare(source);
    assert_ne!(source, target);
    let old = array_header(source).unwrap();
    let new = array_header(target).expect("Array growth target is not an exact owned Array");
    assert_eq!(new.as_ref().gc_flags & GC_FLAG_FORWARDED, 0);
    assert!(
        new.as_ref().size >= old.as_ref().size,
        "Array replacement shrank its physical allocation"
    );
    let callback = ARRAY_GROWTH.with(Cell::get).unwrap().transfer.unwrap();
    assert_eq!(
        callback(source, target),
        1,
        "host refused Array alias/creation-metadata transfer"
    );
}
/// Only POINTER_TAG values are candidates. IEEE numbers, including address
/// bit patterns, retain their original bits. No payload is read without exact
/// ownership, and no callback is made for a non-Array cell.
pub(crate) fn host_array_identity_bits(bits: u64) -> u64 {
    if !host_active() || bits & crate::value::TAG_MASK != crate::value::POINTER_TAG {
        return bits;
    }
    let Some(table) = ARRAY_GROWTH.with(Cell::get) else {
        return bits;
    };
    let address = (bits & crate::value::POINTER_MASK) as usize;
    let Some(_) = (unsafe { array_header(address) }) else {
        return bits;
    };
    assert!(mutator(), "Array identity queried during host trace");
    let anchor = unsafe { table.identity.unwrap()(address) };
    assert!(
        unsafe { array_header(anchor) }.is_some(),
        "host Array identity is not an exact owned Array source"
    );
    crate::value::POINTER_TAG | anchor as u64
}
