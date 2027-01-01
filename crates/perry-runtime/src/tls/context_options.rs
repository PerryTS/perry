//! The options of `tls.createSecureContext`: checked as Node does, and settled
//! into what a connection needs of them.

use super::*;

/// What a SecureContext keeps of its options, in its `context`.
pub(super) const SECURE_CONTEXT_FIELDS: [&str; 10] = [
    "ca",
    "cert",
    "crl",
    "key",
    "pfx",
    "secureOptions",
    "secureProtocol",
    "allowPartialTrustChain",
    "sessionTimeout",
    TICKET_KEYS,
];

/// What it makes of others: a list of passphrases for `key` and `pfx`, and the
/// code points that `ciphers`, `sigalgs` and `ecdhCurve` allow.
pub(super) const SETTLED_FIELDS: [&str; 5] = [
    KEY_PASSPHRASES,
    PFX_PASSPHRASES,
    CIPHER_SUITES,
    SIGNATURE_SCHEMES,
    KEY_EXCHANGE_GROUPS,
];
const TICKET_KEYS: &str = "ticketKeys";
const KEY_PASSPHRASES: &str = "keyPassphrases";
const PFX_PASSPHRASES: &str = "pfxPassphrases";
const CIPHER_SUITES: &str = "cipherSuites";
const SIGNATURE_SCHEMES: &str = "signatureSchemes";
const KEY_EXCHANGE_GROUPS: &str = "keyExchangeGroups";

/// Throws unless `value` can hold a certificate or a key.
fn material_text(value: f64, option: &str) -> String {
    value_to_utf8(value).unwrap_or_else(|| {
        let message = format!(
            "The \"options.{option}\" property must be of type string or an instance of Buffer, TypedArray, or DataView. Received {}",
            crate::fs::validate::describe_received(value)
        );
        crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE")
    })
}

/// A `passphrase`; throws for one of a wrong type.
fn passphrase_text(value: f64) -> Option<String> {
    let js = JSValue::from_bits(value.to_bits());
    if js.is_undefined() || js.is_null() {
        return None;
    }
    let text = strict_string(value);
    Some(text.unwrap_or_else(|| {
        let message = format!(
            "The \"options.passphrase\" property must be of type string. Received {}",
            crate::fs::validate::describe_received(value)
        );
        crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE")
    }))
}

/// Calls `each` with the items of an array, or with a value that is none.
fn for_each_item(value: f64, mut each: impl FnMut(f64, bool)) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(value);
    let Some(array) = array_ptr(value.get_nanbox_f64()) else {
        return each(value.get_nanbox_f64(), false);
    };
    let array = scope.root_raw_mut_ptr(array);
    let mut index = 0;
    while index < array.with_mut_ptr(|it: *mut ArrayHeader| crate::array::js_array_length(it)) {
        each(
            array.with_mut_ptr(|it: *mut ArrayHeader| crate::array::js_array_get_f64(it, index)),
            true,
        );
        index += 1;
    }
}

/// `value[name]` of an item, of any type but undefined and null.
fn item_field(item: &crate::gc::RuntimeHandle<'_>, name: &str) -> f64 {
    match object_ptr(item.get_nanbox_f64()) {
        Some(object) => get_field(object, name),
        None => f64::from_bits(TAG_UNDEFINED),
    }
}

/// Checks `cert`, `ca` or `crl` and replaces it with its texts.
fn settle_material(obj: &crate::gc::RuntimeHandle<'_>, field: &str) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(rooted_field(obj, field));
    if is_falsy_material(value.get_nanbox_f64()) {
        return unsafe { set_rooted_object_field(obj, field, f64::from_bits(TAG_UNDEFINED)) };
    }
    let mut texts = Vec::new();
    for_each_item(value.get_nanbox_f64(), |item, _| {
        let text = material_text(item, field);
        if field == "cert" && !text.is_empty() && !text.contains("-----BEGIN") {
            throw_error_with_code(
                "ERR_OSSL_PEM_NO_START_LINE",
                "error:0480006C:PEM routines::no start line",
            );
        }
        texts.push(text);
    });
    let text = match &texts[..] {
        [] if field == "crl" => f64::from_bits(TAG_UNDEFINED),
        // An empty Buffer is given, where an empty text would be absent.
        [text] if array_ptr(value.get_nanbox_f64()).is_none() && !text.is_empty() => {
            string_value(text)
        }
        _ => owned_string_array(&texts),
    };
    unsafe { set_rooted_object_field(obj, field, text) };
}

/// Checks `key`, where an item of an array may be `{ pem, passphrase }`, and
/// replaces it with its texts. Each has its passphrase in `KEY_PASSPHRASES`.
fn settle_keys(obj: &crate::gc::RuntimeHandle<'_>) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(rooted_field(obj, "key"));
    let common = passphrase_text(rooted_field(obj, "passphrase"));
    if is_falsy_material(value.get_nanbox_f64()) {
        return unsafe { set_rooted_object_field(obj, "key", f64::from_bits(TAG_UNDEFINED)) };
    }
    let (mut texts, mut passphrases) = (Vec::new(), Vec::new());
    for_each_item(value.get_nanbox_f64(), |item, listed| {
        let scope = crate::gc::RuntimeHandleScope::new();
        let item = scope.root_nanbox_f64(item);
        let given = |name| {
            let field = match listed {
                true => item_field(&item, name),
                false => f64::from_bits(TAG_UNDEFINED),
            };
            (field.to_bits() != TAG_UNDEFINED).then_some(field)
        };
        let text = match given("pem") {
            Some(pem) => material_text(pem, "key"),
            None => material_text(item.get_nanbox_f64(), "key"),
        };
        if !text.is_empty() && !text.contains("-----BEGIN") {
            throw_error_with_code(
                "ERR_OSSL_UNSUPPORTED",
                "error:1E08010C:DECODER routines::unsupported",
            );
        }
        texts.push(text);
        passphrases.push(match given("passphrase") {
            Some(own) => passphrase_text(own),
            None => common.clone(),
        });
    });
    unsafe {
        set_rooted_object_field(obj, "key", owned_string_array(&texts));
        set_rooted_object_field(obj, KEY_PASSPHRASES, passphrase_array(&passphrases));
    }
}

/// An array with one text for each item, empty for one without passphrase:
/// OpenSSL takes both alike.
fn passphrase_array(passphrases: &[Option<String>]) -> f64 {
    let texts: Vec<_> = passphrases
        .iter()
        .map(|it| it.clone().unwrap_or_default())
        .collect();
    owned_string_array(&texts)
}

/// Checks `pfx` and replaces it with its bytes as hexadecimal texts, each with
/// its passphrase in `PFX_PASSPHRASES`.
fn settle_pfx(obj: &crate::gc::RuntimeHandle<'_>) {
    let scope = crate::gc::RuntimeHandleScope::new();
    let value = scope.root_nanbox_f64(rooted_field(obj, "pfx"));
    if is_falsy_material(value.get_nanbox_f64()) {
        return unsafe { set_rooted_object_field(obj, "pfx", f64::from_bits(TAG_UNDEFINED)) };
    }
    let common = passphrase_text(rooted_field(obj, "passphrase"));
    let (mut texts, mut passphrases) = (Vec::new(), Vec::new());
    for_each_item(value.get_nanbox_f64(), |item, listed| {
        let scope = crate::gc::RuntimeHandleScope::new();
        let item = scope.root_nanbox_f64(item);
        // Node takes a falsy `buf` or `passphrase` as absent.
        let given = |name| {
            let field = match listed {
                true => item_field(&item, name),
                false => f64::from_bits(TAG_UNDEFINED),
            };
            (!is_falsy_material(field)).then_some(field)
        };
        let bytes = value_to_bytes(given("buf").unwrap_or_else(|| item.get_nanbox_f64()));
        let Some(bytes) = bytes else {
            throw_error_with_code(
                "ERR_CRYPTO_OPERATION_FAILED",
                "Unable to load PFX certificate",
            );
        };
        texts.push(bytes.iter().map(|byte| format!("{byte:02x}")).collect());
        passphrases.push(match given("passphrase") {
            Some(own) => passphrase_text(own),
            None => common.clone(),
        });
    });
    unsafe {
        set_rooted_object_field(obj, "pfx", owned_string_array(&texts));
        set_rooted_object_field(obj, PFX_PASSPHRASES, passphrase_array(&passphrases));
    }
}

fn throw_refusal((code, message): algorithms::Refusal) -> ! {
    match code {
        Some(code @ "ERR_INVALID_ARG_VALUE") => {
            crate::fs::validate::throw_type_error_with_code(&message, code)
        }
        Some(code) => throw_error_with_code(code, &message),
        None => throw_plain_error(&message),
    }
}

/// A text option, or the module's default for it when the program set one.
fn algorithm_text(
    obj: &crate::gc::RuntimeHandle<'_>,
    name: &str,
    default_name: Option<&str>,
    null_is_absent: bool,
) -> Option<String> {
    let value = rooted_field(obj, name);
    let js = JSValue::from_bits(value.to_bits());
    let absent = js.is_undefined() || (js.is_null() && null_is_absent);
    let value = match absent {
        false => value,
        true => crate::object::native_namespace_prop_override_get("tls", default_name?)?,
    };
    let text = strict_string(value);
    Some(text.unwrap_or_else(|| {
        let message = format!(
            "The \"options.{name}\" property must be of type string. Received {}",
            crate::fs::validate::describe_received(value)
        );
        crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE")
    }))
}

/// Checks the options that choose algorithms, and leaves in `obj` the code
/// points they allow.
fn settle_algorithms(obj: &crate::gc::RuntimeHandle<'_>) {
    let keep = |name: &str, codes: &[u16]| {
        let codes: Vec<_> = codes.iter().map(|code| format!("{code:04x}")).collect();
        unsafe { set_rooted_object_field(obj, name, string_value(&codes.join(","))) };
    };
    if let Some(list) = algorithm_text(obj, "sigalgs", None, true) {
        if list.is_empty() {
            crate::fs::validate::throw_type_error_with_code(
                "The property 'options.sigalgs' is invalid. Received ''",
                "ERR_INVALID_ARG_VALUE",
            );
        }
        let codes = algorithms::signatures(&list).unwrap_or_else(|error| throw_refusal(error));
        keep(SIGNATURE_SCHEMES, &codes);
    }
    if let Some(list) = algorithm_text(obj, "ecdhCurve", Some("DEFAULT_ECDH_CURVE"), false) {
        let groups = algorithms::groups(&list).unwrap_or_else(|error| throw_refusal(error));
        if let Some(codes) = groups {
            keep(KEY_EXCHANGE_GROUPS, &codes);
        }
    }
    // An empty text stands for the default one.
    let list = algorithm_text(obj, "ciphers", Some("DEFAULT_CIPHERS"), true)
        .filter(|list| !list.is_empty())
        .or_else(|| {
            crate::object::native_namespace_prop_override_get("tls", "DEFAULT_CIPHERS")
                .and_then(strict_string)
        });
    if let Some(list) = list {
        let ciphers = algorithms::ciphers(&list).unwrap_or_else(|error| throw_refusal(error));
        keep(CIPHER_SUITES, &ciphers.all());
    }
    for name in ["clientCertEngine", "privateKeyEngine"] {
        let engine = rooted_field(obj, name);
        let js = JSValue::from_bits(engine.to_bits());
        if js.is_undefined() || js.is_null() {
            continue;
        }
        if strict_string(engine).is_none() {
            let message = format!(
                "The \"options.{name}\" property must be of type string or one of null or undefined. Received {}",
                crate::fs::validate::describe_received(engine)
            );
            crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
        }
        throw_error_with_code(
            "ERR_CRYPTO_CUSTOM_ENGINE_NOT_SUPPORTED",
            "Custom engines not supported by this OpenSSL",
        );
    }
    let options = rooted_field(obj, "secureOptions");
    if crate::value::js_is_truthy(options) != 0 {
        crate::validators::validate_integer(
            options,
            "secureOptions",
            -9_007_199_254_740_991.0,
            9_007_199_254_740_991.0,
        );
    }
}

/// The versions left of `mask`: a list of TLS 1.3 ciphers alone has no use for
/// 1.2, and `secureOptions` can forbid either.
pub(super) fn narrowed_versions(obj: f64, mask: i32) -> i32 {
    let Some(obj) = object_ptr(obj) else {
        return mask;
    };
    let scope = crate::gc::RuntimeHandleScope::new();
    let obj = &scope.root_raw_mut_ptr(obj);
    let suites = strict_string(rooted_field(obj, CIPHER_SUITES)).unwrap_or_default();
    let only_newest = !suites.is_empty() && suites.split(',').all(|it| it.starts_with("13"));
    let options = JSValue::from_bits(rooted_field(obj, "secureOptions").to_bits());
    let options = match options.is_number() {
        true => options.to_number() as i64 as u32,
        false => 0,
    };
    let forbidden = algorithms::forbidden_versions(options) | i32::from(only_newest);
    match mask & !forbidden & 0b11 {
        0 => perry_abi::TLS_VERSIONS_NONE,
        mask => mask,
    }
}

/// Checks the options of session tickets, and replaces `ticketKeys` with a copy
/// in hexadecimal.
fn settle_tickets(obj: &crate::gc::RuntimeHandle<'_>) {
    let given = |name| {
        let value = rooted_field(obj, name);
        let js = JSValue::from_bits(value.to_bits());
        (!js.is_undefined() && !js.is_null()).then_some(value)
    };
    if let Some(keys) = given(TICKET_KEYS) {
        let bytes = strict_string(keys).is_none().then(|| value_to_bytes(keys));
        let Some(bytes) = bytes.flatten() else {
            let message = format!(
                "The \"options.ticketKeys\" property must be an instance of Buffer, TypedArray, or DataView. Received {}",
                crate::fs::validate::describe_received(keys)
            );
            crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
        };
        if bytes.len() != 48 {
            let message = format!(
                "The property 'options.ticketKeys' must be exactly 48 bytes. Received {}",
                bytes.len()
            );
            crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_VALUE");
        }
        let keys: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        unsafe { set_rooted_object_field(obj, TICKET_KEYS, string_value(&keys)) };
    }
    if let Some(timeout) = given("sessionTimeout") {
        crate::validators::validate_int32(timeout, "options.sessionTimeout", 0, i32::MAX);
    }
}

fn validate_certificate_compression(obj: &crate::gc::RuntimeHandle<'_>) {
    let value = rooted_field(obj, "certificateCompression");
    let js = JSValue::from_bits(value.to_bits());
    if js.is_undefined() || js.is_null() {
        return;
    }
    let Some(arr) = array_ptr(value) else {
        let message = format!(
            "The \"options.certificateCompression\" property must be an Array. Received {}",
            crate::fs::validate::describe_received(value)
        );
        crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
    };
    let len = crate::array::js_array_length(arr);
    for i in 0..len {
        let item = crate::array::js_array_get_f64(arr, i);
        let Some(algorithm) = strict_string(item) else {
            crate::fs::validate::throw_type_error_with_code(
                "The certificate compression algorithm is invalid",
                "ERR_INVALID_ARG_VALUE",
            );
        };
        if !matches!(algorithm.as_str(), "zlib" | "brotli" | "zstd") {
            crate::fs::validate::throw_type_error_with_code(
                "The certificate compression algorithm is invalid",
                "ERR_INVALID_ARG_VALUE",
            );
        }
    }
    if len > 0 && value_to_string(rooted_field(obj, "maxVersion")).as_deref() == Some("TLSv1.2") {
        crate::fs::validate::throw_type_error_with_code(
            "Certificate compression requires TLSv1.3",
            "ERR_INVALID_ARG_VALUE",
        );
    }
}

/// The options of `createSecureContext`, each read once, so that the value
/// checked is the value used; `key`, `cert` and `ca` as text.
pub(super) fn read_secure_context_options(options: f64) -> f64 {
    let scope = crate::gc::RuntimeHandleScope::new();
    let options = scope.root_nanbox_f64(options);
    let read = scope.root_raw_mut_ptr(crate::object::js_object_alloc(0, 0));
    let options = options.get_nanbox_f64();
    let js = JSValue::from_bits(options.to_bits());
    let result = || read.with_mut_ptr(|read: *mut ObjectHeader| ptr_value(read));
    let source = object_ptr(options).map(|obj| scope.root_raw_mut_ptr(obj));
    // Node takes a falsy value as `{}`: the defaults of the module count.
    let absent = js.is_undefined() || js.is_null() || crate::value::js_is_truthy(options) == 0;
    if source.is_none() && !absent {
        let message = format!(
            "The \"options\" argument must be of type object. Received {}",
            crate::fs::validate::describe_received(options)
        );
        crate::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE");
    }
    for name in SECURE_CONTEXT_FIELDS.iter().chain(&[
        "minVersion",
        "maxVersion",
        "sigalgs",
        "ecdhCurve",
        "ciphers",
        "certificateCompression",
        "clientCertEngine",
        "privateKeyEngine",
        "passphrase",
    ]) {
        let Some(source) = &source else { break };
        let value = rooted_field(source, name);
        if !JSValue::from_bits(value.to_bits()).is_undefined() {
            unsafe { set_rooted_object_field(&read, name, value) };
        }
    }
    let obj = &read;
    if crate::value::js_is_truthy(rooted_field(&obj, "secureProtocol")) != 0 {
        for bound in ["minVersion", "maxVersion"] {
            let version = JSValue::from_bits(rooted_field(&obj, bound).to_bits());
            if !version.is_undefined() && !version.is_null() {
                let version = json_text(rooted_field(&obj, bound));
                let method = json_text(rooted_field(&obj, "secureProtocol"));
                crate::fs::validate::throw_type_error_with_code(
                    &format!(
                        "TLS protocol version {version} conflicts with secureProtocol {method}"
                    ),
                    "ERR_TLS_PROTOCOL_VERSION_CONFLICT",
                );
            }
        }
    }
    validate_protocol_version(rooted_field(&obj, "minVersion"), "minVersion");
    validate_protocol_version(rooted_field(&obj, "maxVersion"), "maxVersion");
    let method = strict_string(rooted_field(&obj, "secureProtocol"));
    if let Some(method) = method.filter(|method| method_versions(method).is_none()) {
        let message = match method.get(..6) {
            Some(old @ ("SSLv2_" | "SSLv3_")) => format!("{} methods disabled", &old[..5]),
            _ => format!("Unknown method: {method}"),
        };
        crate::fs::validate::throw_type_error_with_code(
            &message,
            "ERR_TLS_INVALID_PROTOCOL_METHOD",
        );
    }
    settle_algorithms(&obj);
    validate_certificate_compression(&obj);
    settle_material(&obj, "cert");
    settle_keys(&obj);
    settle_material(&obj, "ca");
    settle_material(&obj, "crl");
    settle_pfx(&obj);
    settle_tickets(&obj);
    result()
}
