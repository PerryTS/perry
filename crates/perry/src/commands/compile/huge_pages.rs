//! Whether the compiler process may use transparent huge pages (Linux).
//!
//! The compiler's allocator asks the kernel for 2 MB pages. When no free 2 MB
//! block exists, each first touch of such a region makes the kernel move
//! memory around to build one, and in a short-lived process that costs more
//! than the pages save. A debug build is all about compile time, so it turns
//! them off for this process, whatever the allocator asks for.
//!
//! The setting is inherited by child processes. The linker may have it; a
//! program Perry starts must not ([`restore_for_program`]).

use std::sync::atomic::{AtomicBool, Ordering};

/// `on` leaves the allocator's own behaviour, `off` turns huge pages off, in
/// every kind of build.
const SWITCH: &str = "PERRY_HUGE_PAGES";
/// The allocator's own switch. A user who set it has decided.
const ALLOCATOR_SWITCH: &str = "MIMALLOC_ALLOW_THP";

/// Whether [`apply`] turned huge pages off in this process, where they were
/// on before.
static TURNED_OFF: AtomicBool = AtomicBool::new(false);

/// Apply the setting for this build. Regions already backed by huge pages
/// keep them; nothing gets a new one.
pub(super) fn apply(debug: bool) {
    let switch = std::env::var(SWITCH).ok();
    let allocator_set = std::env::var_os(ALLOCATOR_SWITCH).is_some_and(|v| !v.is_empty());
    if turn_off(switch.as_deref(), allocator_set, debug) && os::set_disabled(true) {
        TURNED_OFF.store(true, Ordering::Relaxed);
    }
}

/// Precedence: `PERRY_HUGE_PAGES`, then the allocator's variable, then debug
/// builds off and other builds unchanged. Any other value counts as unset.
fn turn_off(switch: Option<&str>, allocator_set: bool, debug: bool) -> bool {
    match switch.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
        Some("off" | "0") => true,
        Some("on" | "1") => false,
        _ => debug && !allocator_set,
    }
}

/// Undo [`apply`] right before starting a compiled program, which would
/// otherwise inherit the setting. Done in this process, not in the child: a
/// hook between fork and exec would make the spawn copy the page tables of a
/// large process. `perry dev` applies the setting again at its next build.
pub(super) fn restore_for_program() {
    if TURNED_OFF.swap(false, Ordering::Relaxed) {
        os::set_disabled(false);
    }
}

#[cfg(target_os = "linux")]
mod os {
    /// Returns whether the setting changed. A kernel that refuses is ignored:
    /// the build is only slower.
    pub(super) fn set_disabled(disabled: bool) -> bool {
        let wanted = libc::c_int::from(disabled);
        // SAFETY: both calls take integers only and touch no memory of ours.
        unsafe {
            let current = libc::prctl(libc::PR_GET_THP_DISABLE, 0, 0, 0, 0);
            current >= 0
                && current != wanted
                && libc::prctl(
                    libc::PR_SET_THP_DISABLE,
                    libc::c_ulong::from(disabled),
                    0 as libc::c_ulong,
                    0 as libc::c_ulong,
                    0 as libc::c_ulong,
                ) == 0
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod os {
    pub(super) fn set_disabled(_disabled: bool) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::turn_off;

    #[test]
    fn switch_then_allocator_variable_then_debug() {
        assert!(!turn_off(None, false, false), "default build: unchanged");
        assert!(turn_off(None, false, true), "debug build: off");
        assert!(!turn_off(None, true, true), "the allocator's variable wins");
        assert!(!turn_off(None, true, false));
        for debug in [false, true] {
            for allocator_set in [false, true] {
                assert!(turn_off(Some("off"), allocator_set, debug));
                assert!(turn_off(Some(" OFF "), allocator_set, debug));
                assert!(!turn_off(Some("on"), allocator_set, debug));
                for unset in ["", "maybe"] {
                    assert_eq!(
                        turn_off(Some(unset), allocator_set, debug),
                        turn_off(None, allocator_set, debug)
                    );
                }
            }
        }
    }

    /// A child inherits the setting until `restore_for_program`.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_started_program_does_not_inherit_the_setting() {
        use super::{os, restore_for_program, Ordering, TURNED_OFF};
        // `THP_enabled` of a child as the kernel reports it (Linux 5.0+).
        let child = || {
            let out = std::process::Command::new("cat")
                .arg("/proc/self/status")
                .output()
                .expect("run cat");
            String::from_utf8_lossy(&out.stdout)
                .lines()
                .find_map(|l| l.strip_prefix("THP_enabled:"))
                .map(|v| v.trim().to_string())
        };
        if child().as_deref() != Some("1") {
            return; // the kernel does not say, or the test runner turned it off
        }
        assert!(os::set_disabled(true));
        assert!(!os::set_disabled(true), "already off: not ours to undo");
        TURNED_OFF.store(true, Ordering::Relaxed);
        assert_eq!(child().as_deref(), Some("0"));
        restore_for_program();
        assert_eq!(child().as_deref(), Some("1"));
        // Only what `apply` did is undone.
        assert!(os::set_disabled(true));
        restore_for_program();
        assert_eq!(child().as_deref(), Some("0"));
        assert!(os::set_disabled(false));
    }
}
