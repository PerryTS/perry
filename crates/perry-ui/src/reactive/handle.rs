//! The handles of state cells: a cell's position, in the band the runtime recognises as states.

use std::ops::Range;
use std::sync::Once;

use perry_ffi::{UI_STATE_ID_BAND_END, UI_STATE_ID_BAND_START};

use super::keyed::states;

unsafe extern "C" {
    fn js_ui_state_handles_install(get: extern "C" fn(i64) -> f64, set: extern "C" fn(i64, f64));
}

extern "C" fn get(handle: i64) -> f64 {
    (states().get)(handle)
}

extern "C" fn set(handle: i64, value: f64) {
    (states().set)(handle, value);
}

const IDS: Range<i64> = UI_STATE_ID_BAND_START as i64..UI_STATE_ID_BAND_END as i64;
const BAND: i64 = IDS.end - IDS.start;

/// The handle of the state at `index`. States past the band take ids from 1: they work
/// wherever the compiler binds the receiver.
pub(super) fn of(index: usize) -> i64 {
    static INSTALL: Once = Once::new();
    // SAFETY: a plain registration of `'static` functions.
    INSTALL.call_once(|| unsafe { js_ui_state_handles_install(get, set) });
    let index = index as i64;
    if index < BAND {
        IDS.start + index
    } else {
        let handle = index - BAND + 1;
        assert!(handle < IDS.start, "perry/ui: too many State cells");
        handle
    }
}

/// The position [`of`] maps to `handle`; `None` for a value that is no state handle.
pub(super) fn index(handle: i64) -> Option<usize> {
    let index = if IDS.contains(&handle) {
        handle - IDS.start
    } else if (1..IDS.start).contains(&handle) {
        BAND + handle - 1
    } else {
        return None;
    };
    Some(index as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn states_past_the_band_keep_distinct_handles() {
        let band = BAND as usize;
        for position in [0, 1, band - 1, band, band + 1] {
            assert_eq!(index(of(position)), Some(position));
        }
        assert_eq!((of(0), of(band)), (IDS.start, 1));
        assert_eq!([index(0), index(-1), index(IDS.end)], [None; 3]);
    }
}
