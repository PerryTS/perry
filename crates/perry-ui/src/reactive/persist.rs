//! `perry dev` keeps plain `State` values across its rebuild restart.
//!
//! The dev command points `PERRY_DEV_STATE` at a file. Every `state_set`
//! rewrites it with the whole state table, and the next process reads it back
//! as its states are created. Without the variable nothing is read or written.
//!
//! A state is identified by its creation index and only numbers and booleans
//! round-trip: heap values (strings, objects, closures) do not survive a new
//! process and are recorded as a placeholder that restores nothing.

use std::cell::RefCell;
use std::path::PathBuf;

const ENV_STATE_FILE: &str = "PERRY_DEV_STATE";
const TAG_FALSE: u64 = 0x7FFC_0000_0000_0003;
const TAG_TRUE: u64 = 0x7FFC_0000_0000_0004;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Number,
    Boolean,
    Other,
}

fn kind_of(bits: u64) -> Kind {
    if bits == TAG_FALSE || bits == TAG_TRUE {
        Kind::Boolean
    } else if (bits >> 48) & 0xFFFC == 0x7FFC {
        Kind::Other
    } else {
        Kind::Number
    }
}

fn encode(states: &[f64]) -> String {
    states
        .iter()
        .map(|v| {
            let bits = v.to_bits();
            match kind_of(bits) {
                Kind::Number => format!("n {bits:016x}\n"),
                Kind::Boolean => format!("b {bits:016x}\n"),
                Kind::Other => "x\n".to_string(),
            }
        })
        .collect()
}

/// Snapshot entries by creation index; `None` marks a value that is not restorable.
fn decode(text: &str) -> Vec<Option<(Kind, u64)>> {
    text.lines()
        .map(|line| {
            let (tag, hex) = line.split_once(' ')?;
            let bits = u64::from_str_radix(hex, 16).ok()?;
            let kind = match tag {
                "n" => Kind::Number,
                "b" => Kind::Boolean,
                _ => return None,
            };
            (kind_of(bits) == kind).then_some((kind, bits))
        })
        .collect()
}

/// The saved value for state `index`, or `initial` when there is none or its
/// kind differs from the freshly created state.
fn restored(snapshot: &[Option<(Kind, u64)>], index: usize, initial: f64) -> f64 {
    match snapshot.get(index) {
        Some(Some((kind, bits))) if *kind == kind_of(initial.to_bits()) => f64::from_bits(*bits),
        _ => initial,
    }
}

struct Session {
    path: PathBuf,
    snapshot: Vec<Option<(Kind, u64)>>,
}

thread_local! {
    static SESSION: RefCell<Option<Option<Session>>> = const { RefCell::new(None) };
}

fn with_session<R>(f: impl FnOnce(&Session) -> R) -> Option<R> {
    SESSION.with(|s| {
        let mut slot = s.borrow_mut();
        let session = slot.get_or_insert_with(|| {
            let path = PathBuf::from(std::env::var_os(ENV_STATE_FILE)?);
            let snapshot = std::fs::read_to_string(&path)
                .map(|t| decode(&t))
                .unwrap_or_default();
            Some(Session { path, snapshot })
        });
        session.as_ref().map(f)
    })
}

/// The value state number `index` starts with.
pub(super) fn on_create(index: usize, initial: f64) -> f64 {
    with_session(|s| restored(&s.snapshot, index, initial)).unwrap_or(initial)
}

/// Rewrites the snapshot after a state changed. Write-then-rename keeps a
/// reader from seeing a torn file when the dev loop kills the process.
pub(super) fn on_change(states: &[f64]) {
    with_session(|s| {
        let tmp = s.path.with_extension("tmp");
        if std::fs::write(&tmp, encode(states)).is_ok() {
            let _ = std::fs::rename(&tmp, &s.path);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const TRUE: f64 = f64::from_bits(TAG_TRUE);
    const FALSE: f64 = f64::from_bits(TAG_FALSE);
    const UNDEFINED: f64 = f64::from_bits(0x7FFC_0000_0000_0001);

    #[test]
    fn numbers_and_booleans_round_trip() {
        let snap = decode(&encode(&[3.5, TRUE, f64::NAN, -0.0]));
        assert_eq!(restored(&snap, 0, 0.0), 3.5);
        assert_eq!(restored(&snap, 1, FALSE).to_bits(), TAG_TRUE);
        assert!(restored(&snap, 2, 0.0).is_nan());
        assert_eq!(restored(&snap, 3, 0.0).to_bits(), (-0.0f64).to_bits());
    }

    #[test]
    fn kind_mismatch_starts_fresh() {
        let snap = decode(&encode(&[3.5, TRUE]));
        assert_eq!(restored(&snap, 0, TRUE).to_bits(), TAG_TRUE);
        assert_eq!(restored(&snap, 1, 7.0), 7.0);
    }

    #[test]
    fn heap_values_and_extra_states_are_not_restored() {
        let heap = f64::from_bits(0x7FFF_0000_1234_5678);
        let snap = decode(&encode(&[heap, UNDEFINED]));
        assert_eq!(restored(&snap, 0, 9.0), 9.0);
        assert_eq!(restored(&snap, 1, 9.0), 9.0);
        assert_eq!(restored(&snap, 2, 9.0), 9.0);
    }

    #[test]
    fn garbage_lines_restore_nothing() {
        let snap = decode("n zz\nb 0000000000000001\nwhat\n");
        assert!((0..3).all(|i| restored(&snap, i, 1.0) == 1.0));
    }
}
