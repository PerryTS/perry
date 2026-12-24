//! How `util.inspect` and the console print a KeyObject and a CryptoKey.
use super::native_object::{format_described, NativeInspect};
use crate::value::JSValue;

fn is_crypto_key(value: f64) -> bool {
    let jsval = JSValue::from_bits(value.to_bits());
    jsval.is_pointer()
        && crate::buffer::crypto_key_meta(jsval.reference_payload() as usize).is_some()
}

/// Whether `value` is a KeyObject or a CryptoKey.
pub(crate) fn is_key(value: f64) -> bool {
    let jsval = JSValue::from_bits(value.to_bits());
    crate::string::asymmetric_key_meta(value).is_some()
        || (jsval.is_pointer() && crate::buffer::is_key_cell(jsval.reference_payload() as usize))
}

/// The text of a key at the top level, `None` for any other value.
pub(crate) fn inspected_key(value: f64) -> Option<String> {
    format_key(value, 0)
}

/// The text of a key inside `depth` other values, `None` for any other value.
pub(super) fn format_key(value: f64, depth: usize) -> Option<String> {
    if !is_crypto_key(value) {
        return format_key_object(value);
    }
    let settings = super::inspect_settings();
    if !settings.custom_inspect || depth > settings.depth {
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
        let addr = crate::value::js_nanbox_get_pointer(key.get_nanbox_f64()) as usize;
        // SAFETY: `key` is rooted and `is_crypto_key` holds for it.
        let value = unsafe { crate::object::crypto_key_property_value(addr, name.as_bytes()) };
        if let Some(value) = value {
            emit(name, f64::from_bits(value.bits()));
        }
    }
}

/// The properties of a KeyObject are getters of its prototype, which only
/// `showHidden` lists.
fn format_key_object(value: f64) -> Option<String> {
    let jsval = JSValue::from_bits(value.to_bits());
    let asymmetric: &[&str] = &["asymmetricKeyType", "asymmetricKeyDetails", "type"];
    let (class, getters) = match crate::string::asymmetric_key_meta(value) {
        Some((1, _)) => ("PublicKeyObject", asymmetric),
        Some(_) => ("PrivateKeyObject", asymmetric),
        None if jsval.is_pointer()
            && crate::buffer::is_secret_key(jsval.reference_payload() as usize) =>
        {
            ("SecretKeyObject", &["symmetricKeySize", "type"][..])
        }
        None => return None,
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
