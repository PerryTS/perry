//! A non-moving version-3 test host for tests outside `gc` that build host
//! realm intrinsics: every managed allocation of the calling thread is the
//! host's until the thread ends.
use super::*;
use std::cell::RefCell;
use std::collections::HashSet;

thread_local! {
    static OWNED: RefCell<HashSet<usize>> = RefCell::new(HashSet::new());
    /// The realm a test names current: the host records it on every
    /// allocation as its immutable creation-realm metadata, as a browser
    /// host records its entered realm (0: none).
    static CURRENT_REALM: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    static CREATION_REALM: RefCell<std::collections::HashMap<usize, u32>> =
        RefCell::new(std::collections::HashMap::new());
}

/// Name the realm whose code allocates from now on (test host metadata).
pub(crate) fn enter_test_realm(realm: u32) {
    CURRENT_REALM.with(|current| current.set(realm));
}

/// The creation realm the test host recorded for `payload` (0: none).
pub(crate) fn test_creation_realm(payload: usize) -> u32 {
    CREATION_REALM.with(|realms| realms.borrow().get(&payload).copied().unwrap_or(0))
}

/// The kinds a browser host stamps with the entered realm (Feather
/// `CaptureAllocationRealm`): ECMAScript objects. Strings, symbols, bigints
/// and runtime metadata records have no creation realm, and neither has a
/// birth whose kind byte carries [`crate::gc::HOST_BIRTH_NO_REALM`].
fn host_stamps_realm(kind: u8) -> bool {
    matches!(
        kind,
        1 | 2 | 4 | 5 | 7..=12 | 14..=18 | 20 | 64..=75 | 78 | 96..=107 | 109 | 110
    )
}

/// Forget `payloads` as the host's (a reclaimed allocation): `owns` answers 0
/// from now on. The memory is never reused by the test host.
pub(crate) fn forget_test_payloads(payloads: &[usize]) {
    OWNED.with(|owned| {
        let mut owned = owned.borrow_mut();
        for payload in payloads {
            owned.remove(payload);
        }
    });
}

/// Every payload the test host owns now.
pub(crate) fn test_host_payloads() -> Vec<usize> {
    OWNED.with(|owned| owned.borrow().iter().copied().collect())
}

/// Whether the test host owns `payload` (a live allocation).
pub(crate) fn test_host_owns(payload: usize) -> bool {
    OWNED.with(|owned| owned.borrow().contains(&payload))
}

unsafe extern "C" fn allocate(size: usize, align: usize, kind: u8) -> *mut u8 {
    let align = align.max(GC_HEADER_SIZE).max(16);
    let layout = std::alloc::Layout::from_size_align(size + align, align).unwrap();
    let base = std::alloc::alloc_zeroed(layout);
    assert!(!base.is_null());
    let payload = base.add(align);
    OWNED.with(|owned| owned.borrow_mut().insert(payload as usize));
    let realm = CURRENT_REALM.with(|current| current.get());
    if realm != 0 && host_stamps_realm(kind) {
        CREATION_REALM.with(|realms| realms.borrow_mut().insert(payload as usize, realm));
    }
    payload
}
unsafe extern "C" fn reallocate(_: *mut u8, _: usize) -> *mut u8 {
    unreachable!("no relocation in the test host")
}
unsafe extern "C" fn collect() -> u64 {
    0
}
unsafe extern "C" fn owns(addr: usize) -> u32 {
    OWNED.with(|owned| u32::from(owned.borrow().contains(&addr)))
}
unsafe extern "C" fn note(_: u32, _: usize) -> u32 {
    1
}
unsafe extern "C" fn safepoint() -> u32 {
    1
}
unsafe extern "C" fn live() -> usize {
    0
}
unsafe extern "C" fn transfer(source: usize, target: usize) -> u32 {
    assert_eq!((owns(source), owns(target)), (1, 1));
    *((target - GC_HEADER_SIZE) as *mut usize).sub(1) = source;
    1
}
unsafe extern "C" fn identity(source: usize) -> usize {
    source
}

/// Install the test host on the calling (fresh) thread.
pub(crate) fn install_test_host() {
    crate::string::reset_native_program_atom_directory();
    unsafe { std::env::set_var("PERRY_EXPERIMENTAL_EXTERNAL_GC_FOUNDATION", "1") };
    let table = HostGC {
        version: 3,
        size: std::mem::size_of::<HostGC>() as u32,
        allocate,
        reallocate,
        collect,
        owns_payload: owns,
    };
    assert_eq!(unsafe { perry_gc_set_host(&table) }, 1);
    let growth = array_growth::HostArrayGrowthV1 {
        version: 1,
        size: std::mem::size_of::<array_growth::HostArrayGrowthV1>() as u32,
        transfer: Some(transfer),
        identity: Some(identity),
    };
    assert_eq!(
        unsafe { array_growth::perry_gc_set_host_array_growth_v1(&growth) },
        1
    );
    let bytes = HostExternalBytesV1 {
        version: 1,
        size: std::mem::size_of::<HostExternalBytesV1>() as u32,
        note,
        safepoint,
        live_bytes: live,
    };
    assert_eq!(unsafe { perry_gc_set_host_external_bytes_v1(&bytes) }, 1);
}
