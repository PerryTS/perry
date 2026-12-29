//! How `util.inspect` and the console print a KeyObject and a CryptoKey. The
//! printer is linked only into programs that can make a key.
use super::native_object::{NativeInspect, format_described};
use crate::feature_hooks::Hook;
use crate::value::JSValue;

/// The text of a key inside so many other values; `None` for one that prints as
/// the ordinary object it is.
static PRINTER: Hook<fn(f64, usize) -> Option<String>> = Hook::empty();

/// Called before the first key is made.
pub fn install_key_printer() {
    PRINTER.set(format_known_key);
}

fn is_crypto_key(value: f64) -> bool {
    crate::crypto_key::crypto_key_meta(value).is_some()
}

/// Whether `value` is a KeyObject or a CryptoKey.
#[inline(never)]
pub(crate) fn is_key(value: f64) -> bool {
    crate::key_object::is_key_object(value) || is_crypto_key(value)
}

/// The text of a key as a string of the program; any other value is returned.
#[inline(never)]
pub(crate) fn key_as_text(value: f64) -> f64 {
    let Some(text) = format_key(value, 0) else {
        return value;
    };
    let text = crate::string::js_string_from_bytes(text.as_ptr(), text.len() as u32);
    f64::from_bits(JSValue::string_ptr(text).bits())
}

/// The text of a key inside `depth` other values, `None` for any other value.
#[inline(never)]
pub(super) fn format_key(value: f64, depth: usize) -> Option<String> {
    if !is_key(value) {
        return None;
    }
    match PRINTER.get() {
        Some(print) => print(value, depth),
        None => Some("[KeyObject]".to_string()),
    }
}

fn format_known_key(value: f64, depth: usize) -> Option<String> {
    if !is_crypto_key(value) {
        return format_key_object(value);
    }
    let settings = super::inspect_settings();
    if !settings.custom_inspect || super::past_depth(depth) {
        return Some("CryptoKey {}".to_string());
    }
    let native = NativeInspect {
        name: "CryptoKey",
        past_depth: Some("CryptoKey {}"),
        fields: crypto_key_fields,
    };
    Some(format_described(value, depth, native))
}

fn crypto_key_fields(key: f64, emit: &mut dyn FnMut(&str, f64)) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let key = scope.root_nanbox_f64(key);
    for name in ["type", "extractable", "algorithm", "usages"] {
        let key = key.get_nanbox_f64();
        // SAFETY: `key` is rooted until its last use.
        let value = unsafe { crate::crypto_key::crypto_key_property_value(key, name.as_bytes()) };
        if let Some(value) = value {
            emit(name, f64::from_bits(value.bits()));
        }
    }
}

/// The properties of a KeyObject are getters of its prototype, which only
/// `showHidden` lists.
fn format_key_object(value: f64) -> Option<String> {
    if has_own_properties(value) {
        return None;
    }
    let asymmetric: &[&str] = &["asymmetricKeyType", "asymmetricKeyDetails", "type"];
    let class = crate::key_object::class_name(value)?;
    let getters = match crate::key_object::asymmetric_key_meta(value) {
        Some(_) => asymmetric,
        None => &["symmetricKeySize", "type"][..],
    };
    if !super::inspect_settings().show_hidden {
        return Some(format!("{class} [KeyObject] {{}}"));
    }
    let getters: String = (getters.iter())
        .map(|name| format!("  [{name}]: [Getter],\n"))
        .collect();
    Some(format!(
        "{class} [KeyObject] {{\n{getters}  [Symbol(Symbol.toStringTag)]: 'KeyObject'\n}}"
    ))
}

/// Whether a program gave the KeyObject `value` properties, which the ordinary
/// object layout prints after its class.
fn has_own_properties(value: f64) -> bool {
    use crate::object::{key_attrs, key_view, object_keys};
    let Some(object) = crate::native_payload::any_object(value) else {
        return false;
    };
    // SAFETY: a live object, and nothing below allocates.
    unsafe {
        let keys = object_keys(object);
        !keys.is_null()
            && (0..keys.count()).any(|i| {
                !key_view::position_is_hole(object, keys, i)
                    && !key_attrs::entry_is_private(key_attrs::keys_entry(keys.arr(), i))
            })
    }
}
