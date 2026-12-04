//! Native side-storage accounting belongs to the installed collector. Birth
//! and finalization only report bytes; collection is serviced at a precise
//! mutator safepoint through the same host/coordinator as ordinary GC.

use super::*;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct HostExternalBytesV1 {
    pub version: u32,
    pub size: u32,
    /// event 1 allocates, event 2 frees. Bookkeeping only: no GC/JS/allocation.
    pub note: unsafe extern "C" fn(u32, usize) -> u32,
    /// May service pending pressure via the installed atomic host collector.
    pub safepoint: unsafe extern "C" fn() -> u32,
    /// Observational, allocation-free count of current native side bytes.
    pub live_bytes: unsafe extern "C" fn() -> usize,
}

#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(std::mem::size_of::<HostExternalBytesV1>() == 32);
    assert!(std::mem::align_of::<HostExternalBytesV1>() == 8);
    assert!(std::mem::offset_of!(HostExternalBytesV1, note) == 8);
    assert!(std::mem::offset_of!(HostExternalBytesV1, safepoint) == 16);
    assert!(std::mem::offset_of!(HostExternalBytesV1, live_bytes) == 24);
};

crate::perry_thread_local! {
    static EXTERNAL_BYTES: Cell<Option<HostExternalBytesV1>> = const { Cell::new(None) };
    static NOTING_BYTES: Cell<bool> = const { Cell::new(false) };
    static SERVICING_BYTES: Cell<bool> = const { Cell::new(false) };
}

pub(super) fn callback_active() -> bool {
    NOTING_BYTES.with(Cell::get) || SERVICING_BYTES.with(Cell::get)
}

pub(super) fn bookkeeping_active() -> bool {
    NOTING_BYTES.with(Cell::get)
}

pub(super) fn is_installed() -> bool {
    EXTERNAL_BYTES.with(Cell::get).is_some()
}

pub(super) fn reset_if_quiescent() -> bool {
    if callback_active() {
        return false;
    }
    if EXTERNAL_BYTES
        .with(Cell::get)
        .is_some_and(|table| unsafe { (table.live_bytes)() != 0 })
    {
        return false;
    }
    EXTERNAL_BYTES.with(|slot| slot.set(None));
    true
}

/// Observational counter for embedding diagnostics and teardown proofs.
#[unsafe(no_mangle)]
pub extern "C" fn perry_gc_host_external_live_bytes_v1() -> usize {
    EXTERNAL_BYTES
        .with(Cell::get)
        .map_or(0, |table| unsafe { (table.live_bytes)() })
}

/// Install after the host, before side-storage births. All callbacks are code
/// pointers; no managed payload or host context is retained by this table.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_gc_set_host_external_bytes_v1(
    table: *const HostExternalBytesV1,
) -> u32 {
    if !host_active()
        || gc_is_suppressed()
        || TRACING.with(Cell::get)
        || PHASE.with(Cell::get) == 1
        || STATE.with(|s| s.query.get()).is_some()
        || callback_active()
    {
        return 0;
    }
    if table.is_null() {
        return u32::from(reset_if_quiescent());
    }
    if EXTERNAL_BYTES.with(Cell::get).is_some()
        || (*table).version != 1
        || (*table).size as usize != std::mem::size_of::<HostExternalBytesV1>()
        || ((*table).live_bytes)() != 0
    {
        return 0;
    }
    EXTERNAL_BYTES.with(|slot| slot.set(Some(*table)));
    1
}

pub(crate) fn host_note_external_bytes(event: u32, bytes: usize) -> bool {
    if !host_active() {
        return false;
    }
    if bytes == 0 {
        return true;
    }
    assert!(matches!(event, 1 | 2));
    if event == 1 {
        assert!(
            !TRACING.with(Cell::get)
                && PHASE.with(Cell::get) != 1
                && !SERVICING_BYTES.with(Cell::get),
            "side-storage birth during host collection"
        );
    }
    let table = EXTERNAL_BYTES
        .with(Cell::get)
        .expect("host external-byte accounting is not installed");
    assert!(
        !NOTING_BYTES.with(|slot| slot.replace(true)),
        "recursive external-byte accounting"
    );
    let result = unsafe { (table.note)(event, bytes) };
    NOTING_BYTES.with(|slot| slot.set(false));
    assert_eq!(result, 1, "host rejected external-byte accounting");
    if event == 1 {
        super::super::set_safepoint_pending(true);
    }
    true
}

pub(super) fn service() {
    if gc_is_suppressed() {
        return;
    }
    let Some(table) = EXTERNAL_BYTES.with(Cell::get) else {
        return;
    };
    assert!(!callback_active(), "recursive external-byte safepoint");
    SERVICING_BYTES.with(|slot| slot.set(true));
    let result = unsafe { (table.safepoint)() };
    SERVICING_BYTES.with(|slot| slot.set(false));
    assert_eq!(result, 1, "host rejected external-byte safepoint");
    super::super::set_safepoint_pending(false);
}

#[cfg(test)]
mod tests {
    use super::*;
    thread_local! {
        static LIVE: Cell<usize> = const { Cell::new(0) };
        static SERVICES: Cell<usize> = const { Cell::new(0) };
    }
    unsafe extern "C" fn note(event: u32, bytes: usize) -> u32 {
        assert!(bookkeeping_active());
        assert_eq!(
            perry_gc_host_trace_begin_v3(1),
            0,
            "bookkeeping must not enter tracing"
        );
        LIVE.with(|live| {
            let next = match event {
                1 => live.get().checked_add(bytes),
                2 => live.get().checked_sub(bytes),
                _ => None,
            };
            match next {
                Some(next) => {
                    live.set(next);
                    1
                }
                None => 2,
            }
        })
    }
    unsafe extern "C" fn safepoint() -> u32 {
        SERVICES.with(|count| count.set(count.get() + 1));
        1
    }
    unsafe extern "C" fn live() -> usize {
        LIVE.with(Cell::get)
    }
    unsafe extern "C" fn allocate(_: usize, _: usize, _: u8) -> *mut u8 {
        panic!("unexpected managed allocation")
    }
    unsafe extern "C" fn reallocate(_: *mut u8, _: usize) -> *mut u8 {
        panic!("unexpected managed reallocation")
    }
    unsafe extern "C" fn collect() -> u64 {
        panic!("unexpected collection during accounting")
    }
    unsafe extern "C" fn owns(_: usize) -> u32 {
        0
    }

    #[test]
    fn external_bytes_birth_and_free_only_note_and_shutdown_requires_quiescence() {
        assert!(!host_active());
        assert!(!is_installed());
        LIVE.with(|live| live.set(0));
        SERVICES.with(|count| count.set(0));
        let table = HostExternalBytesV1 {
            version: 1,
            size: std::mem::size_of::<HostExternalBytesV1>() as u32,
            note,
            safepoint,
            live_bytes: live,
        };
        unsafe {
            assert_eq!(perry_gc_set_host_external_bytes_v1(&table), 0);
            STATE.with(|host| {
                host.host.set(Some(HostGC {
                    version: 3,
                    size: std::mem::size_of::<HostGC>() as u32,
                    allocate,
                    reallocate,
                    collect,
                    owns_payload: owns,
                }))
            });
            let invalid = HostExternalBytesV1 { size: 0, ..table };
            assert_eq!(perry_gc_set_host_external_bytes_v1(&invalid), 0);
            assert_eq!(perry_gc_set_host_external_bytes_v1(&table), 1);
            assert!(host_note_external_bytes(1, 65536));
            assert_eq!(live(), 65536);
            assert_eq!(SERVICES.with(Cell::get), 0);
            assert_eq!(perry_gc_set_host_external_bytes_v1(std::ptr::null()), 0);
            {
                let _suppress = GcSuppressScope::new();
                crate::gc::js_gc_loop_safepoint();
                assert_eq!(SERVICES.with(Cell::get), 0);
            }
            crate::gc::js_gc_loop_safepoint();
            assert_eq!(SERVICES.with(Cell::get), 1);
            // Free notification is legal during collection, but must not service
            // pressure or allocate/collect recursively.
            TRACING.with(|tracing| tracing.set(true));
            assert!(host_note_external_bytes(2, 65536));
            TRACING.with(|tracing| tracing.set(false));
            assert_eq!(SERVICES.with(Cell::get), 1);
            assert_eq!(perry_gc_set_host_external_bytes_v1(std::ptr::null()), 1);
            STATE.with(|host| host.host.set(None));
        }
        assert!(!host_note_external_bytes(1, 123));
    }
}
