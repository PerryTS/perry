//! Numeric wall and performance clocks.
use std::time::{SystemTime, UNIX_EPOCH};

/// The clock of the program's `Date`, which `mock.timers` can replace.
pub(crate) fn wall_millis() -> f64 {
    crate::effect!(host_read, clock);
    crate::timer::js_mock_timers_date_now().unwrap_or_else(real_wall_millis)
}

/// The clock of the runtime's own reads: `mock.timers` does not reach it.
pub(crate) fn real_wall_millis() -> f64 {
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    {
        return crate::snap_census::input_call("clock.wall_millis", &format!("{:?}", ()), || {
            crate::effect!(host_read, clock);
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis() as f64)
                .unwrap_or(0.0)
        });
    }
    #[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
    {
        #[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
        {
            crate::effect!(host_read, clock);
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_millis() as f64)
                .unwrap_or(0.0)
        }
    }
}

/// performance.now() — high-resolution time in milliseconds (sub-ms precision).
/// Returns ms since performance.timeOrigin as f64.
#[unsafe(no_mangle)]
pub extern "C" fn js_performance_now() -> f64 {
    #[cfg(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64"))]
    {
        return crate::snap_census::input_call("clock.performance", &format!("{:?}", ()), || {
            crate::effect!(host_read, clock);
            crate::perf_clock::performance_now_ms()
        });
    }
    #[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
    {
        #[cfg(not(all(perry_gc_instruments, target_os = "linux", target_arch = "x86_64")))]
        {
            crate::effect!(host_read, clock);
            crate::perf_clock::performance_now_ms()
        }
    }
}
