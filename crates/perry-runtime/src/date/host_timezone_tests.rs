//! Native provider integration tests use a fresh process so installing an
//! immutable process backend cannot alter the standalone Date regression suite.
use super::*;
use crate::host_timezone::{HostTimezone, HostZoneName};
use std::sync::atomic::{AtomicUsize, Ordering};
static ZONE: AtomicUsize = AtomicUsize::new(0);
static QUERIES: AtomicUsize = AtomicUsize::new(0);
extern "C" fn name() -> HostZoneName {
    let bytes: &'static [u8] = if ZONE.load(Ordering::Relaxed) == 0 {
        b"Europe/Berlin"
    } else {
        b"America/New_York"
    };
    HostZoneName {
        data: bytes.as_ptr(),
        len: bytes.len(),
    }
}
extern "C" fn offset(data: *const u8, len: usize, seconds: i64, local: u32, out: *mut i64) -> u32 {
    QUERIES.fetch_add(1, Ordering::Relaxed);
    let zone = unsafe { std::slice::from_raw_parts(data, len) };
    if zone == b"UTC" || zone == b"GMT" {
        unsafe {
            *out = 0;
        }
        return 1;
    }
    if !zone.is_empty() && zone != b"Europe/Berlin" && zone != b"America/New_York" {
        return 2;
    }
    let berlin = zone == b"Europe/Berlin" || zone.is_empty() && ZONE.load(Ordering::Relaxed) == 0;
    let value = if berlin {
        // Former offset through the skipped/repeated local hour, unlike UTC.
        let start = components_to_timestamp(2024, 3, 31, if local == 0 { 1 } else { 3 }, 0, 0);
        let end = components_to_timestamp(2024, 10, 27, if local == 0 { 1 } else { 3 }, 0, 0);
        if (start..end).contains(&seconds) {
            7200
        } else {
            3600
        }
    } else {
        let start = components_to_timestamp(2024, 3, 10, if local == 0 { 7 } else { 3 }, 0, 0);
        let end = components_to_timestamp(2024, 11, 3, if local == 0 { 6 } else { 2 }, 0, 0);
        if (start..end).contains(&seconds) {
            -14400
        } else {
            -18000
        }
    };
    unsafe {
        *out = value;
    }
    1
}
#[test]
fn native_provider_routes_local_paths_and_invalidates_name() {
    const CHILD: &str = "PERRY_TEST_NATIVE_DATE_TIMEZONE_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "date::host_timezone_tests::native_provider_routes_local_paths_and_invalidates_name", "--test-threads=1"])
            .env(CHILD, "1").status().unwrap();
        assert!(status.success());
        return;
    }
    let backend = HostTimezone {
        version: 1,
        size: std::mem::size_of::<HostTimezone>() as u32,
        name: Some(name),
        offset: Some(offset),
    };
    assert_eq!(
        unsafe { crate::host_timezone::perry_date_install_host_timezone_v1(&backend) },
        1
    );
    assert_eq!(
        unsafe { crate::host_timezone::perry_date_install_host_timezone_v1(&backend) },
        1
    );
    let scope = crate::gc::RuntimeHandleScope::new();
    let winter = scope.root_nanbox_f64(alloc_date_cell(1704067200000.0));
    let summer = scope.root_nanbox_f64(alloc_date_cell(1719792000000.0));
    assert_eq!(host_time_zone_name(), "Europe/Berlin");
    assert_eq!(js_date_get_timezone_offset(winter.get_nanbox_f64()), -60.0);
    assert_eq!(js_date_get_timezone_offset(summer.get_nanbox_f64()), -120.0);
    assert_eq!(js_date_get_hours(winter.get_nanbox_f64()), 1.0);
    assert_eq!(js_date_get_hours(summer.get_nanbox_f64()), 2.0);
    let gap = scope.root_nanbox_f64(js_date_new_local_components(
        2024.0, 2.0, 31.0, 2.0, 30.0, 0.0, 0.0,
    ));
    let overlap = scope.root_nanbox_f64(js_date_new_local_components(
        2024.0, 9.0, 27.0, 2.0, 30.0, 0.0, 0.0,
    ));
    assert_eq!(js_date_get_time(gap.get_nanbox_f64()), 1711848600000.0);
    assert_eq!(js_date_get_time(overlap.get_nanbox_f64()), 1729989000000.0);
    for text in [
        "2024-03-31T02:30:00",
        "2024/3/31 02:30:00",
        "Mar 31 2024 02:30:00",
    ] {
        assert_eq!(parse_date_string(text), 1711848600000.0, "{text}");
    }
    assert_eq!(parse_date_string("2024-10-27T02:30:00"), 1729989000000.0);
    assert_eq!(parse_date_string("2024-03-31T02:30:00Z"), 1711852200000.0);
    assert_eq!(parse_date_string("2024-03-31"), 1711843200000.0);
    let setter = scope.root_nanbox_f64(alloc_date_cell(1711841400000.0));
    assert_eq!(
        js_date_apply_setter(setter.get_nanbox_f64(), 0, 3, [2.0].as_ptr(), 1),
        1711848600000.0
    );
    let calls = QUERIES.load(Ordering::Relaxed);
    assert_eq!(js_date_get_utc_hours(winter.get_nanbox_f64()), 0.0);
    assert_eq!(js_date_get_time(winter.get_nanbox_f64()), 1704067200000.0);
    assert_eq!(
        QUERIES.load(Ordering::Relaxed),
        calls,
        "UTC paths bypass local provider"
    );
    let invalid = scope.root_nanbox_f64(js_date_new_local_components(
        1000000.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0,
    ));
    assert!(js_date_get_time(invalid.get_nanbox_f64()).is_nan());
    assert_eq!(
        QUERIES.load(Ordering::Relaxed),
        calls,
        "invalid wall clocks never query backend"
    );
    ZONE.store(1, Ordering::Relaxed);
    crate::host_timezone::perry_date_timezone_changed_v1();
    assert_eq!(host_time_zone_name(), "America/New_York");
    assert_eq!(js_date_get_timezone_offset(winter.get_nanbox_f64()), 300.0);
    assert_eq!(js_date_get_timezone_offset(summer.get_nanbox_f64()), 240.0);
    assert_eq!(js_date_get_time(winter.get_nanbox_f64()), 1704067200000.0);
    assert_eq!(zone_offset_seconds("UTC", 0), 0);
    assert_eq!(zone_offset_seconds("+05:45", 0), 20700);
    assert_eq!(
        crate::host_timezone::offset("Not/AZone", 0, false),
        Some(Err(crate::host_timezone::UnknownZone))
    );
}
