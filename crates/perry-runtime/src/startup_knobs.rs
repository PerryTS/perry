//! The startup knob checks of `gc_init` in one pass over the environment
//! (R-STATIC-BAND S4.7).
//!
//! A runtime built without the GC instruments refuses every instrument knob
//! (`gc::instruments::INSTRUMENT_KNOBS`), and one built without hot-diag
//! refuses every hot-diag knob (`hot_diag::HOT_DIAG_KNOBS`). Reading them one
//! `getenv` at a time scans the whole environment once per knob; the first
//! `js_gc_init` of the process walks the environment once instead and answers both
//! checks from that pass, with the per-knob semantics: a knob's first
//! `NAME=value` entry is the one `getenv` would return, an instrument knob
//! counts when its value is non-empty, a hot-diag knob when its value is
//! UTF-8 and arms a sink (`hot_diag::sink_from_value`), and the knob reported
//! is the first set one in list order.
//!
//! The pass is one `std::env::vars_os` walk (std's environment lock held),
//! on the thread of the process's first `js_gc_init`. Every other thread
//! keeps the per-knob reads.

// With both instrument sets linked in there is nothing to check.
#![cfg_attr(all(perry_gc_instruments, perry_hot_diag), allow(dead_code))]

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, Ordering};

/// The answer of one pass: the first set knob of each list, in list order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct StartupKnobs {
    pub(crate) instrument: Option<&'static str>,
    pub(crate) hot_diag: Option<&'static str>,
}

/// Every knob of both lists starts with this.
const PREFIX: &[u8] = b"PERRY_";

static FIRST_ENTRY_TAKEN: AtomicBool = AtomicBool::new(false);

thread_local! {
    static WALK_ALLOWED: Cell<bool> = const { Cell::new(false) };
}

/// Called by `js_gc_init`: the process's first entry thread may walk.
pub(crate) fn note_program_entry() {
    if !FIRST_ENTRY_TAKEN.swap(true, Ordering::AcqRel) {
        WALK_ALLOWED.with(|allowed| allowed.set(true));
    }
}

/// The one-pass answer, or `None` where the caller must read knob by knob
/// (not the first entry thread, a target without a walk, or nothing to
/// check because both instrument sets are linked in).
pub(crate) fn take_startup_knob_walk() -> Option<StartupKnobs> {
    if !WALK_ALLOWED.with(|allowed| allowed.replace(false)) {
        return None;
    }
    let instrument_knobs: &[&'static str] = {
        #[cfg(not(perry_gc_instruments))]
        {
            crate::gc::instruments::INSTRUMENT_KNOBS
        }
        #[cfg(perry_gc_instruments)]
        {
            &[]
        }
    };
    let hot_diag_knobs: &[&'static str] = {
        #[cfg(not(perry_hot_diag))]
        {
            crate::hot_diag::HOT_DIAG_KNOBS
        }
        #[cfg(perry_hot_diag)]
        {
            &[]
        }
    };
    if instrument_knobs.is_empty() && hot_diag_knobs.is_empty() {
        return Some(StartupKnobs::default());
    }
    let entries = environ_entries()?;
    Some(scan_knobs(entries, instrument_knobs, hot_diag_knobs))
}

/// The knob answer for a sequence of `NAME=value` environment entries.
pub(crate) fn scan_knobs(
    entries: impl Iterator<Item = impl AsRef<[u8]>>,
    instrument_knobs: &[&'static str],
    hot_diag_knobs: &[&'static str],
) -> StartupKnobs {
    debug_assert!(instrument_knobs.len() <= 64 && hot_diag_knobs.len() <= 64);
    let (mut instrument_seen, mut instrument_set) = (0u64, 0u64);
    let (mut hot_seen, mut hot_set) = (0u64, 0u64);
    for entry in entries {
        let entry = entry.as_ref();
        let Some(rest) = entry.strip_prefix(PREFIX) else {
            continue;
        };
        let Some(eq) = rest.iter().position(|&b| b == b'=') else {
            continue;
        };
        let name = &entry[..PREFIX.len() + eq];
        let value = &rest[eq + 1..];
        if let Some(index) = instrument_knobs.iter().position(|k| k.as_bytes() == name) {
            let bit = 1u64 << index;
            if instrument_seen & bit == 0 {
                instrument_seen |= bit;
                if !value.is_empty() {
                    instrument_set |= bit;
                }
            }
        }
        if let Some(index) = hot_diag_knobs.iter().position(|k| k.as_bytes() == name) {
            let bit = 1u64 << index;
            if hot_seen & bit == 0 {
                hot_seen |= bit;
                let arms = std::str::from_utf8(value)
                    .ok()
                    .is_some_and(|value| crate::hot_diag::sink_from_value(value).is_some());
                if arms {
                    hot_set |= bit;
                }
            }
        }
    }
    let first =
        |knobs: &[&'static str], set: u64| (set != 0).then(|| knobs[set.trailing_zeros() as usize]);
    StartupKnobs {
        instrument: first(instrument_knobs, instrument_set),
        hot_diag: first(hot_diag_knobs, hot_set),
    }
}

/// The `PERRY_` entries of the environment as `NAME=value`, in environment
/// order, from one pass of `std::env::vars_os` (which takes std's lock).
fn environ_entries() -> Option<impl Iterator<Item = Vec<u8>>> {
    #[cfg(unix)]
    use std::os::unix::ffi::OsStrExt;
    Some(std::env::vars_os().filter_map(|(name, value)| {
        #[cfg(unix)]
        {
            if !name.as_bytes().starts_with(PREFIX) {
                return None;
            }
            let mut entry = Vec::with_capacity(name.len() + 1 + value.len());
            entry.extend_from_slice(name.as_bytes());
            entry.push(b'=');
            entry.extend_from_slice(value.as_bytes());
            Some(entry)
        }
        #[cfg(not(unix))]
        {
            let (name, value) = (name.to_str()?, value.to_str()?);
            if !name.as_bytes().starts_with(PREFIX) {
                return None;
            }
            Some(format!("{name}={value}").into_bytes())
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::scan_knobs;

    const INSTR: &[&str] = &["PERRY_GC_CENSUS", "PERRY_GC_VERIFY_MARK"];
    const HOT: &[&str] = &["PERRY_REGEX_DIAG", "PERRY_ENUM_DIAG"];

    fn scan(entries: &[&[u8]]) -> super::StartupKnobs {
        scan_knobs(entries.iter().copied(), INSTR, HOT)
    }

    /// The walk only measures `PERRY_` entries: every knob must carry it.
    #[test]
    fn every_startup_knob_has_the_walk_prefix() {
        #[cfg(not(perry_gc_instruments))]
        for knob in crate::gc::instruments::INSTRUMENT_KNOBS {
            assert!(knob.as_bytes().starts_with(super::PREFIX), "{knob}");
        }
        #[cfg(not(perry_hot_diag))]
        for knob in crate::hot_diag::HOT_DIAG_KNOBS {
            assert!(knob.as_bytes().starts_with(super::PREFIX), "{knob}");
        }
    }

    #[test]
    fn walk_answers_like_the_per_knob_reads() {
        assert_eq!(scan(&[b"PATH=/bin", b"HOME=/root"]), Default::default());
        // Empty instrument value = unset; list order wins over env order.
        let k = scan(&[
            b"PERRY_GC_VERIFY_MARK=1",
            b"PERRY_GC_CENSUS=",
            b"X=PERRY_GC_CENSUS=1",
        ]);
        assert_eq!(k.instrument, Some("PERRY_GC_VERIFY_MARK"));
        let k = scan(&[b"PERRY_GC_VERIFY_MARK=1", b"PERRY_GC_CENSUS=x"]);
        assert_eq!(k.instrument, Some("PERRY_GC_CENSUS"));
        // getenv returns the first entry of a name: a later duplicate does not count.
        let k = scan(&[b"PERRY_GC_CENSUS=", b"PERRY_GC_CENSUS=1"]);
        assert_eq!(k.instrument, None);
        // Hot-diag spelling: off words and whitespace disarm, paths arm.
        let k = scan(&[b"PERRY_REGEX_DIAG= off ", b"PERRY_ENUM_DIAG=/tmp/x"]);
        assert_eq!(k.hot_diag, Some("PERRY_ENUM_DIAG"));
        let k = scan(&[b"PERRY_REGEX_DIAG=\xff", b"PERRY_ENUM_DIAG=0"]);
        assert_eq!(k.hot_diag, None);
        // A prefix of a knob name is another name.
        let k = scan(&[b"PERRY_GC_CENSUSX=1", b"PERRY_GC=1"]);
        assert_eq!(k.instrument, None);
    }
}
