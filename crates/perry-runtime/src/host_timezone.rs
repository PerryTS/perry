//! Optional native timezone provider. Stores code pointers and immutable native
//! identifier bytes only; never owns managed values or changes DateCell layout.
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct HostZoneName {
    /// Immutable UTF-8 retained by the host until process exit, including after
    /// timezone changes. The native ICU adapter owns its identifier intern set.
    pub data: *const u8,
    pub len: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct HostTimezone {
    pub version: u32,
    pub size: u32,
    pub name: Option<extern "C" fn() -> HostZoneName>,
    /// Seconds EAST of UTC; local=1 interprets a wall clock using the former
    /// offset for both skipped and repeated times (ECMAScript compatible).
    /// Empty zone selects the current host zone. 1=success, 2=unknown zone,
    /// 0=backend failure. Callbacks must not invoke JS or collect managed data.
    pub offset: Option<extern "C" fn(*const u8, usize, i64, u32, *mut i64) -> u32>,
}
const _: () = {
    assert!(std::mem::size_of::<HostZoneName>() == 2 * std::mem::size_of::<usize>());
    assert!(std::mem::size_of::<HostTimezone>() == 8 + 2 * std::mem::size_of::<usize>());
};

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct UnknownZone;

struct Service {
    host: OnceLock<HostTimezone>,
    generation: AtomicU64,
    name: Mutex<Option<(u64, &'static str)>>,
}
impl Service {
    const fn new() -> Self {
        Self {
            host: OnceLock::new(),
            generation: AtomicU64::new(0),
            name: Mutex::new(None),
        }
    }
    fn install(&self, value: HostTimezone) -> bool {
        if value.version != 1
            || value.size as usize != std::mem::size_of::<HostTimezone>()
            || value.name.is_none()
            || value.offset.is_none()
        {
            return false;
        }
        let same = |other: &HostTimezone| {
            std::ptr::fn_addr_eq(other.name.unwrap(), value.name.unwrap())
                && std::ptr::fn_addr_eq(other.offset.unwrap(), value.offset.unwrap())
        };
        if let Some(previous) = self.host.get() {
            return same(previous);
        }
        match self.host.set(value) {
            Ok(()) => true,
            Err(_) => same(self.host.get().expect("concurrent timezone installation")),
        }
    }
    fn changed(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
    }
    fn name(&self) -> Option<&'static str> {
        let host = self.host.get()?;
        loop {
            let generation = self.generation.load(Ordering::Acquire);
            if let Some((seen, name)) = *self.name.lock().expect("native timezone cache poisoned") {
                if seen == generation {
                    return Some(name);
                }
            }
            // No Rust cache lock is held across the host callback.
            let value = (host.name.expect("installed timezone name callback"))();
            assert!(
                !value.data.is_null() && value.len != 0 && value.len <= isize::MAX as usize,
                "native timezone name unavailable"
            );
            let bytes = unsafe { std::slice::from_raw_parts(value.data, value.len) };
            let name = std::str::from_utf8(bytes).expect("native timezone name must be UTF-8");
            let mut cache = self.name.lock().expect("native timezone cache poisoned");
            if self.generation.load(Ordering::Acquire) != generation {
                continue;
            }
            *cache = Some((generation, name));
            return Some(name);
        }
    }
    fn offset(&self, zone: &str, seconds: i64, local: bool) -> Option<Result<i64, UnknownZone>> {
        let host = self.host.get()?;
        let mut result = 0;
        match (host.offset.expect("installed timezone offset callback"))(
            zone.as_ptr(),
            zone.len(),
            seconds,
            u32::from(local),
            &mut result,
        ) {
            1 => Some(Ok(result)),
            2 => Some(Err(UnknownZone)),
            status => panic!(
                "native timezone backend failed (status {status}); UTC substitution is forbidden"
            ),
        }
    }
}
// Process-lifetime service: code pointers, scalar generation and a borrowed
// immutable C++ identifier. These are not JS roots and require no GC scanner.
static SERVICE: Service = Service::new();

#[unsafe(no_mangle)]
pub unsafe extern "C" fn perry_date_install_host_timezone_v1(host: *const HostTimezone) -> u32 {
    if host.is_null() || !host.is_aligned() {
        return 0;
    }
    u32::from(SERVICE.install(unsafe { *host }))
}
#[unsafe(no_mangle)]
pub extern "C" fn perry_date_timezone_changed_v1() {
    SERVICE.changed();
}
pub(crate) fn installed() -> bool {
    SERVICE.host.get().is_some()
}
pub(crate) fn name() -> Option<&'static str> {
    SERVICE.name()
}
pub(crate) fn offset(zone: &str, seconds: i64, local: bool) -> Option<Result<i64, UnknownZone>> {
    SERVICE.offset(zone, seconds, local)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    static ZONE: AtomicUsize = AtomicUsize::new(0);
    static NAMES: AtomicUsize = AtomicUsize::new(0);
    extern "C" fn name() -> HostZoneName {
        NAMES.fetch_add(1, Ordering::Relaxed);
        let value: &'static [u8] = if ZONE.load(Ordering::Relaxed) == 0 {
            b"Europe/Berlin"
        } else {
            b"America/New_York"
        };
        HostZoneName {
            data: value.as_ptr(),
            len: value.len(),
        }
    }
    extern "C" fn offset(
        data: *const u8,
        len: usize,
        seconds: i64,
        local: u32,
        out: *mut i64,
    ) -> u32 {
        assert!(local <= 1);
        let zone = unsafe { std::slice::from_raw_parts(data, len) };
        if zone == b"unknown" {
            return 2;
        }
        if zone == b"failure" {
            return 0;
        }
        unsafe {
            *out = seconds + i64::from(local) * 100 + if zone.is_empty() { 3600 } else { -18000 };
        }
        1
    }
    extern "C" fn other_name() -> HostZoneName {
        HostZoneName {
            data: b"Etc/UTC".as_ptr(),
            len: 7,
        }
    }
    fn backend() -> HostTimezone {
        HostTimezone {
            version: 1,
            size: std::mem::size_of::<HostTimezone>() as u32,
            name: Some(name),
            offset: Some(offset),
        }
    }
    #[test]
    fn validates_abi_and_idempotent_immutable_provider() {
        let service = Service::new();
        assert!(service.name().is_none());
        assert!(service.offset("", 0, false).is_none());
        for bad in [
            HostTimezone {
                version: 2,
                ..backend()
            },
            HostTimezone {
                size: 8,
                ..backend()
            },
            HostTimezone {
                name: None,
                ..backend()
            },
            HostTimezone {
                offset: None,
                ..backend()
            },
        ] {
            assert!(!service.install(bad));
        }
        assert!(service.install(backend()));
        assert!(service.install(backend()));
        assert!(!service.install(HostTimezone {
            name: Some(other_name),
            ..backend()
        }));
        assert_eq!(
            std::mem::align_of::<HostTimezone>(),
            std::mem::align_of::<usize>()
        );
    }
    #[test]
    fn notification_invalidates_names_but_retains_old_native_bytes() {
        let service = Service::new();
        ZONE.store(0, Ordering::Relaxed);
        NAMES.store(0, Ordering::Relaxed);
        assert!(service.install(backend()));
        let old = service.name().unwrap();
        assert_eq!(old, "Europe/Berlin");
        assert_eq!(service.name(), Some(old));
        assert_eq!(NAMES.load(Ordering::Relaxed), 1);
        ZONE.store(1, Ordering::Relaxed);
        service.changed();
        assert_eq!(service.name(), Some("America/New_York"));
        assert_eq!(old, "Europe/Berlin");
        assert_eq!(NAMES.load(Ordering::Relaxed), 2);
    }
    #[test]
    fn utc_and_local_queries_preserve_direction_and_unknown_is_not_zero() {
        let service = Service::new();
        assert!(service.install(backend()));
        assert_eq!(service.offset("", -1, false), Some(Ok(3599)));
        assert_eq!(service.offset("", -1, true), Some(Ok(3699)));
        assert_eq!(service.offset("explicit", 1, false), Some(Ok(-17999)));
        assert_eq!(service.offset("unknown", 0, false), Some(Err(UnknownZone)));
        // A backend failure (status 0) panics; the runtime test harness treats
        // any panic as a failure, so that path is not exercised here.
    }
}
