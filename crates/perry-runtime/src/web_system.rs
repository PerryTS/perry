//! `perry/system` for `--target web-runtime`, returning what the native hosts
//! return. Preferences and keychain are `localStorage` entries; the rest asks the
//! page ([`crate::web_host`]) and does nothing under any other host.
//!
//! A `Str` argument arrives as a `StringHeader` address in an `i64`.

use crate::gc::RuntimeHandleScope;
use crate::value::JSValue;
use crate::web_host::{self, put};
use crate::web_storage::{self, js_string};

const UNDEFINED: f64 = f64::from_bits(crate::value::TAG_UNDEFINED);
const KEYCHAIN_PREFIX: &str = "__pk_";
/// `localStorage` holds only strings, so a preference entry is tagged: `\x01n` is
/// a number, `\x01s` a string that itself starts with `\x01`, the rest is a string.
const NUMBER_TAG: &str = "\x01n";
const ESCAPE_TAG: &str = "\x01s";
/// The previous layout's entry for a numeric preference, still read.
const NUMBER_PREFIX: &str = "__pn_";

fn read(string: i64) -> String {
    js_string(crate::value::js_nanbox_string(string))
}

fn boxed(value: &str) -> f64 {
    crate::value::js_nanbox_string(new_string(value))
}

fn new_string(value: &str) -> i64 {
    crate::string::js_string_from_bytes(value.as_ptr(), value.len() as u32) as i64
}

fn ask(op: u8, strings: &[&str]) -> Vec<u8> {
    let mut request = Vec::new();
    for value in strings {
        put(&mut request, value.as_bytes());
    }
    web_host::call(op, &request).unwrap_or_default()
}

fn get(key: &str) -> f64 {
    web_storage::local_get(key).map_or(UNDEFINED, |value| boxed(&value))
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_preferences_get(key: i64) -> f64 {
    let key = read(key);
    let Some(stored) = web_storage::local_get(&key) else {
        let number = web_storage::local_get(&(NUMBER_PREFIX.to_owned() + &key));
        return number
            .and_then(|number| number.parse().ok())
            .unwrap_or(UNDEFINED);
    };
    if let Some(number) = stored.strip_prefix(NUMBER_TAG) {
        return number.parse().unwrap_or(UNDEFINED);
    }
    boxed(stored.strip_prefix(ESCAPE_TAG).unwrap_or(&stored))
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_preferences_set(key: i64, value: f64) {
    let key = read(key);
    let scope = RuntimeHandleScope::new();
    // Boxing and the first storage access allocate.
    let value = scope.root_nanbox_f64(value);
    let kind = JSValue::from_bits(value.get_nanbox_f64().to_bits());
    let tagged = if kind.is_number() {
        Some(format!("{NUMBER_TAG}{}", value.get_nanbox_f64()))
    } else if kind.is_any_string() {
        let text = js_string(value.get_nanbox_f64());
        text.starts_with('\x01')
            .then(|| ESCAPE_TAG.to_owned() + &text)
    } else {
        None
    };
    let stored = tagged.map_or_else(|| value.get_nanbox_f64(), |tagged| boxed(&tagged));
    web_storage::local_set(&key, stored);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_keychain_save(key: i64, value: i64) {
    let (key, value) = (read(key), read(value));
    // Legacy swallows a full quota here, unlike `preferencesSet`.
    web_storage::local_try_set(&(KEYCHAIN_PREFIX.to_owned() + &key), &value);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_keychain_get(key: i64) -> f64 {
    get(&(KEYCHAIN_PREFIX.to_owned() + &read(key)))
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_keychain_delete(key: i64) {
    web_storage::local_remove(&(KEYCHAIN_PREFIX.to_owned() + &read(key)));
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_open_url(url: i64) {
    ask(web_host::OPEN_URL, &[&read(url)]);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_is_dark_mode() -> i64 {
    ask(web_host::DARK_MODE, &[])
        .first()
        .map_or(0, |&b| b.into())
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_get_device_idiom() -> i64 {
    let reply = ask(web_host::DEVICE_IDIOM, &[]);
    match std::str::from_utf8(&reply) {
        Ok(idiom) if !idiom.is_empty() => new_string(idiom),
        _ => new_string("desktop"),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_haptic_play(kind: i64) {
    ask(web_host::HAPTIC, &[&read(kind)]);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_share_url(url: i64, title: i64) {
    ask(web_host::SHARE_URL, &[&read(url), &read(title)]);
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_notification_send(title: i64, body: i64) {
    ask(web_host::NOTIFY, &[&read(title), &read(body)]);
}

// The web has no counterpart for the rest.

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_notification_register_remote(_callback: f64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_notification_on_receive(_callback: f64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_notification_on_background_receive(_callback: f64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_notification_on_tap(_callback: f64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_notification_cancel(_id: i64) {}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_get_locale() -> i64 {
    // The language alone, at most two letters, as the native hosts cut it.
    let reply = ask(web_host::LOCALE, &[]);
    let language: String = String::from_utf8_lossy(&reply)
        .chars()
        .take_while(|&c| c != '-')
        .take(2)
        .collect();
    new_string(if language.is_empty() { "en" } else { &language })
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_get_device_model() -> i64 {
    new_string(&String::from_utf8_lossy(&ask(web_host::DEVICE_MODEL, &[])))
}

#[unsafe(no_mangle)]
pub extern "C" fn perry_system_get_app_icon(_path: i64) -> i64 {
    0
}

#[cfg(not(target_env = "p1"))]
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_audio_start() -> i64 {
    0
}

#[cfg(not(target_env = "p1"))]
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_audio_stop() {}

// The meters read as a native host's do before `audioStart`.

#[cfg(not(target_env = "p1"))]
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_audio_get_level() -> f64 {
    0.0
}

#[cfg(not(target_env = "p1"))]
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_audio_get_peak() -> f64 {
    0.0
}

/// `count` levels of silence, capped at the native ring's 256.
#[cfg(not(target_env = "p1"))]
#[unsafe(no_mangle)]
pub extern "C" fn perry_system_audio_get_waveform(count: f64) -> f64 {
    let count = (count as usize).min(256) as u32;
    let waveform = crate::array::js_array_alloc(count);
    for _ in 0..count {
        crate::array::js_array_push_f64(waveform, 0.0);
    }
    crate::value::js_nanbox_pointer(waveform as i64)
}
