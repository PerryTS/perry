//! The store that the programs of an app group share, such as an app and its widgets.

use super::defaults::{self, Defaults};
use perry_ffi::copy_string_from_raw;
use perry_ui::storage::Preference;
use std::ffi::CStr;

/// The `app_group` of `perry.toml`.
fn configured_suite() -> Option<String> {
    // Reached by its C name because a backend and the runtime can be built with different
    // features, which gives the Rust function a different symbol in each.
    unsafe extern "C" {
        fn perry_app_group_suite_name(out_len: *mut i32) -> *const u8;
    }
    unsafe {
        let mut len = 0;
        let name = perry_app_group_suite_name(&mut len);
        if name.is_null() || len <= 0 {
            return None;
        }
        let name = std::slice::from_raw_parts(name, len as usize);
        std::str::from_utf8(name).ok().map(str::to_string)
    }
}

/// On macOS a suite works without an entitlement, so there is always one.
#[cfg(target_os = "macos")]
fn suite() -> Option<String> {
    configured_suite()
        .or_else(|| std::env::var("PERRY_APP_GROUP").ok())
        .or_else(|| Some("group.perryapp".to_string()))
}

#[cfg(not(target_os = "macos"))]
fn suite() -> Option<String> {
    configured_suite()
}

fn store(function: &'static CStr) -> Option<Defaults> {
    let store = suite().and_then(|name| defaults::of_suite(&name));
    if store.is_none() {
        perry_ui::unsupported::warn(
            function,
            c"no app group: set `app_group = \"group.com.example.shared\"` in perry.toml, in the section of the system",
        );
    }
    store
}

fn key(key_ptr: i64) -> Option<String> {
    let key = unsafe { copy_string_from_raw(key_ptr as *const u8) };
    (!key.is_empty()).then_some(key)
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_app_group_set(key_ptr: i64, value_ptr: i64) {
    let value = unsafe { copy_string_from_raw(value_ptr as *const u8) };
    if let (Some(key), Some(store)) = (key(key_ptr), store(c"perry_system_app_group_set")) {
        defaults::set(&store, &key, Preference::Text(value));
        defaults::publish(&store);
    }
}

/// An empty string when there is no value for the key.
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_app_group_get(key_ptr: i64) -> i64 {
    let value = key(key_ptr)
        .zip(store(c"perry_system_app_group_get"))
        .and_then(|(key, store)| defaults::get(&store, &key));
    match value {
        Some(Preference::Text(text)) => perry_ui::js::raw_string(&text),
        Some(Preference::Number(number)) => perry_ui::js::raw_string(&number.to_string()),
        None => perry_ui::empty_string(),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_app_group_delete(key_ptr: i64) {
    if let (Some(key), Some(store)) = (key(key_ptr), store(c"perry_system_app_group_delete")) {
        defaults::remove(&store, &key);
        defaults::publish(&store);
    }
}
