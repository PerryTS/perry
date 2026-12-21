//! The texts created as `Text(content, id)`, which `setText(id, value)` updates.

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

use super::{ops, str_from_header};

static TEXT_IDS: Mutex<BTreeMap<String, i64>> = Mutex::new(BTreeMap::new());

/// Name the text `handle`. An empty id names nothing; a repeated id moves to the new text.
pub(super) fn register(id: String, handle: i64) {
    if !id.is_empty() {
        TEXT_IDS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id, handle);
    }
}

/// Does nothing when no text has that id.
pub(super) fn set_text(id: &str, value: &str) {
    let handle = TEXT_IDS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(id)
        .copied();
    if let Some(handle) = handle {
        (ops().set_text)(handle, value);
    }
}

unsafe fn string_or_empty(ptr: *const u8) -> String {
    if ptr.is_null() {
        String::new()
    } else {
        unsafe { str_from_header(ptr) }
    }
}

/// # Safety
/// `id` is null or a runtime string.
pub unsafe fn name_text(handle: i64, id: *const u8) {
    register(unsafe { string_or_empty(id) }, handle);
}

/// # Safety
/// `id` and `value` are null or runtime strings.
pub unsafe fn set_text_by_id(id: *const u8, value: *const u8) {
    let (id, value) = unsafe { (string_or_empty(id), string_or_empty(value)) };
    set_text(&id, &value);
}
