//! PRIVATE runtime source counterpart. Existing NativeHandle layout/descriptor
//! owns one ordinary Array bag; only this exact internal family may be admitted.
//! No JSValue is hidden in the native Box and no owner-address registry exists.
use super::custody::RootWord;
use crate::gc::RuntimeHandleScope;
use crate::native_handle::NativeHandleHeader;
use std::ffi::c_void;
pub(crate) const TYPE_ID: u64 = 0x1179_8efb_4213_c8b0;
const IMPORTS: u32 = 0;
const SNAPSHOT: u32 = 3;
const ABRUPT: u32 = 4;
const HAS_ABRUPT: u32 = 5;
const METHOD_OWNER: u32 = 6;
const BAG_LENGTH: u32 = 7;
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Module,
    Instance,
    External,
}
struct Resource {
    generation: u64,
    kind: Kind,
    handle: *mut c_void,
    drop_handle: unsafe extern "C" fn(*mut c_void),
}
static VTABLE: crate::native_payload::PayloadVTable = crate::native_payload::PayloadVTable {
    drop: drop_resource,
    stream: None,
};
unsafe extern "C" fn drop_resource(resource: *mut c_void, _: *mut c_void) {
    let resource = Box::from_raw(resource.cast::<Resource>());
    if !resource.handle.is_null() {
        (resource.drop_handle)(resource.handle);
    }
}
/// Exact pre-allocation family authentication, called from the shared native
/// payload constructor BEFORE gc_malloc permits kind15 in native-Wasm mode.
pub(crate) fn permits(
    type_id: u64,
    vtable: &crate::native_payload::PayloadVTable,
    callbacks: bool,
) -> bool {
    type_id == TYPE_ID && std::ptr::eq(vtable, &VTABLE) && !callbacks
}
unsafe fn resource(cell: *mut NativeHandleHeader) -> *mut Resource {
    assert!(crate::gc::host_owns_payload(cell as usize));
    let header = crate::gc::header_from_trusted_user_ptr(cell.cast());
    assert_eq!((*header).obj_type, crate::gc::GC_TYPE_NATIVE_HANDLE);
    assert_eq!((*cell).type_id, TYPE_ID);
    assert_eq!(
        (*cell).finalizer,
        (&VTABLE as *const crate::native_payload::PayloadVTable)
            .cast_mut()
            .cast()
    );
    assert_ne!((*cell).flags & crate::native_payload::VTABLE_WORD, 0);
    crate::native_handle::native_handle_rust_payload_ptr(cell, TYPE_ID).cast()
}
unsafe fn bag(cell: *mut NativeHandleHeader) -> *mut crate::array::ArrayHeader {
    crate::JSValue::from_bits((*cell).owner).as_pointer::<crate::array::ArrayHeader>() as *mut _
}
unsafe fn set(cell: *mut NativeHandleHeader, slot: u32, value: f64) {
    crate::array::js_array_set_f64(bag(cell), slot, value);
}
unsafe fn get(cell: *mut NativeHandleHeader, slot: u32) -> f64 {
    super::common::private_slot(bag(cell), slot)
}
/// Create an owning CLOSED resource cell first, so a start import can use its
/// stable context token before the instance's native handle has been returned.
pub(crate) unsafe fn new(
    kind: Kind,
    imports: f64,
    method_owner: f64,
    dropper: unsafe extern "C" fn(*mut c_void),
) -> *mut NativeHandleHeader {
    let scope = RuntimeHandleScope::new();
    let imports = scope.root_nanbox_f64(imports);
    let method_owner = scope.root_nanbox_f64(method_owner);
    let _publication = crate::gc::GcSuppressScope::new();
    let values = scope.root_raw_mut_ptr(crate::array::js_array_alloc_with_length(BAG_LENGTH));
    let generation = super::owner_index::next_generation();
    let payload = Box::into_raw(Box::new(Resource {
        generation,
        kind,
        handle: std::ptr::null_mut(),
        drop_handle: dropper,
    }));
    let cell = scope.root_raw_mut_ptr(crate::native_handle::native_handle_new_rust_payload(
        payload.cast(),
        TYPE_ID,
        &VTABLE,
        "Perry.NativeWasm.Resource",
        false,
    ));
    cell.with_mut_ptr::<NativeHandleHeader, _>(|raw| {
        let owner = values.with_mut_ptr::<crate::array::ArrayHeader, _>(|values| {
            crate::value::js_nanbox_pointer(values as i64).to_bits()
        });
        crate::gc::runtime_store_gc_jsvalue_slot(
            raw as usize,
            std::ptr::addr_of_mut!((*raw).owner) as usize,
            owner,
        );
        set(raw, IMPORTS, imports.get_nanbox_f64());
        set(raw, METHOD_OWNER, method_owner.get_nanbox_f64());
        crate::native_handle::native_handle_set_external_bytes(
            raw,
            std::mem::size_of::<Resource>(),
        );
        super::owner_index::register(raw, generation);
        raw
    })
}
/// Called once after successful native creation. Failure leaves a closed cell
/// whose finalizer only frees its own native Box. No drop ownership is lost.
pub(crate) unsafe fn adopt(cell: *mut NativeHandleHeader, kind: Kind, handle: *mut c_void) {
    assert!(!handle.is_null());
    let payload = &mut *resource(cell);
    assert_eq!(payload.kind as u8, kind as u8);
    assert!(payload.handle.is_null());
    payload.handle = handle;
}
/// Build a new ordinary managed edge bag from a quiescent native snapshot.
/// Root EVERY incoming word before any managed birth, then publish one owner
/// edge. Stale Store arena entries are absent unless a live resource reaches them.
pub(crate) unsafe fn publish_snapshot(cell: *mut NativeHandleHeader, words: &[RootWord]) {
    let scope = RuntimeHandleScope::new();
    let cell = scope.root_raw_mut_ptr(cell);
    let roots: Vec<_> = words
        .iter()
        .map(|word| {
            assert_eq!(word.reserved, 0);
            match word.kind {
                1 => scope.root_nanbox_u64(word.bits),
                2 => {
                    assert!(crate::gc::host_owns_payload(word.bits as usize));
                    scope.root_nanbox_f64(crate::value::js_nanbox_pointer(word.bits as i64))
                }
                _ => panic!("invalid native snapshot word"),
            }
        })
        .collect();
    let values = scope.root_raw_mut_ptr(crate::array::js_array_alloc_with_length(
        roots.len().try_into().unwrap(),
    ));
    for (index, value) in roots.iter().enumerate() {
        values.with_mut_ptr::<crate::array::ArrayHeader, _>(|values| {
            crate::array::js_array_set_f64(
                values,
                index.try_into().unwrap(),
                value.get_nanbox_f64(),
            )
        });
    }
    let previous = cell.with_mut_ptr::<NativeHandleHeader, _>(|cell| get(cell, SNAPSHOT));
    if crate::JSValue::from_bits(previous.to_bits()).is_pointer() {
        // Active native calls entered with this bag as their custody.
        super::custody::retain_superseded(previous.to_bits());
    }
    let snapshot = values.with_mut_ptr::<crate::array::ArrayHeader, _>(|values| {
        crate::value::js_nanbox_pointer(values as i64)
    });
    cell.with_mut_ptr::<NativeHandleHeader, _>(|cell| set(cell, SNAPSHOT, snapshot));
}
/// Returning status2 from InvokeV2 is legal only AFTER this exact tagged value
/// is in a traced slot. No allocation or JS invocation occurs in the store.
pub(crate) unsafe fn park_abrupt(cell: *mut NativeHandleHeader, value: f64) {
    set(cell, ABRUPT, value);
    set(cell, HAS_ABRUPT, f64::from_bits(crate::value::TAG_TRUE));
}
pub(crate) unsafe fn take_abrupt(cell: *mut NativeHandleHeader) -> Option<f64> {
    if get(cell, HAS_ABRUPT).to_bits() != crate::value::TAG_TRUE {
        return None;
    }
    let value = get(cell, ABRUPT);
    set(cell, ABRUPT, f64::from_bits(crate::value::TAG_UNDEFINED));
    set(
        cell,
        HAS_ABRUPT,
        f64::from_bits(crate::value::TAG_UNDEFINED),
    );
    Some(value)
}

/// Weak-index lookup validates exact allocation provenance BEFORE reading kind,
/// family, vtable or generation. Generation prevents aliasing an address reuse.
pub(crate) unsafe fn current_generation(cell: *mut NativeHandleHeader) -> Option<u64> {
    if !crate::gc::host_owns_payload(cell as usize) {
        return None;
    }
    let header = crate::gc::header_from_trusted_user_ptr(cell.cast());
    if (*header).obj_type != crate::gc::GC_TYPE_NATIVE_HANDLE {
        return None;
    }
    if (*cell).type_id != TYPE_ID
        || (*cell).finalizer
            != (&VTABLE as *const crate::native_payload::PayloadVTable)
                .cast_mut()
                .cast()
        || (*cell).flags & crate::native_payload::VTABLE_WORD == 0
    {
        return None;
    }
    resource(cell).as_ref().map(|r| r.generation)
}
pub(crate) unsafe fn native_resource(cell: *mut NativeHandleHeader) -> (Kind, *mut c_void) {
    let r = &*resource(cell);
    (r.kind, r.handle)
}

pub(crate) unsafe fn imports(cell: *mut NativeHandleHeader) -> f64 {
    get(cell, IMPORTS)
}

/// Follow only exact private NativeCell edges already published in ordinary
/// managed snapshot bags. No Store lookup, guessed pointer scan, managed birth
/// or JS occurs. Needed when a re-exported function invokes its origin instance.
pub(crate) unsafe fn take_reachable_abrupt(cell: *mut NativeHandleHeader) -> Option<f64> {
    let mut pending = vec![cell];
    let mut seen = std::collections::BTreeSet::new();
    while let Some(cell) = pending.pop() {
        if !seen.insert(cell as usize) || current_generation(cell).is_none() {
            continue;
        }
        if let Some(value) = take_abrupt(cell) {
            return Some(value);
        }
        let snapshot = get(cell, SNAPSHOT);
        let value = crate::JSValue::from_bits(snapshot.to_bits());
        if !value.is_pointer() {
            continue;
        }
        let array = value.as_pointer::<crate::array::ArrayHeader>();
        for i in 0..crate::array::js_array_length(array) {
            let value =
                crate::JSValue::from_bits(crate::array::js_array_get_f64(array, i).to_bits());
            if value.is_pointer() {
                let candidate = value.as_pointer::<NativeHandleHeader>() as *mut _;
                if current_generation(candidate).is_some() {
                    pending.push(candidate)
                }
            }
        }
    }
    None
}

pub(super) unsafe fn method_owner(cell: *mut NativeHandleHeader) -> f64 {
    get(cell, METHOD_OWNER)
}
