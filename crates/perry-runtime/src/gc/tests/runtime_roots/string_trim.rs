use super::*;
use crate::string::{self, trim_cache};

fn assert_payload(source: *const crate::StringHeader, expected: &[u8]) {
    assert_eq!(
        unsafe { string::OwnedStringBytes::copy_from_header(source) }.as_bytes(),
        expected
    );
}

struct TrimCacheGuard;

impl TrimCacheGuard {
    fn new() -> Self {
        trim_cache::test_clear_trim_cache();
        Self
    }
}

impl Drop for TrimCacheGuard {
    fn drop(&mut self) {
        trim_cache::test_clear_trim_cache();
    }
}

#[test]
fn trim_cache_scanner_is_registered() {
    crate::gc::gc_init();
    assert!(crate::gc::roots::MUTABLE_ROOT_SCANNERS.with(|scanners| {
        scanners.borrow().iter().any(|entry| {
            entry.scanner as usize
                == trim_cache::scan_trim_cache_roots_mut as MutableRootScanner as usize
        })
    }));
}
