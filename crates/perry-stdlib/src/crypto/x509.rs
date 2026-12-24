use super::*;
use perry_runtime::tls::certificate::{
    attribute_short_name, attribute_value, certificate_object, colon_hex, format_time, info_access,
    serial_number, subject_alt_name,
};

pub struct X509Handle {
    der: Vec<u8>,
    cert: x509_cert::Certificate,
    issuer_certificate: Option<Handle>,
}

/// Format an X.500 `Name` the way Node's `cert.subject` / `cert.issuer`
/// do: one `TYPE=value` per line, newline-joined, in encoding order.
pub(super) fn x509_format_name(name: &x509_cert::name::Name) -> String {
    let mut lines: Vec<String> = Vec::new();
    for rdn in name.iter_rdn() {
        for atv in rdn.iter() {
            let oid = atv.oid.to_string();
            let value = attribute_value(atv);
            lines.push(format!("{}={}", attribute_short_name(&oid), value));
        }
    }
    lines.join("\n")
}

fn x509_find_extension<'a>(
    cert: &'a x509_cert::Certificate,
    oid: &str,
) -> Option<&'a x509_cert::ext::Extension> {
    cert.tbs_certificate()
        .extensions()?
        .iter()
        .find(|ext| ext.extn_id.to_string() == oid)
}

fn x509_decoded_subject_alt_name(
    cert: &x509_cert::Certificate,
) -> Option<x509_cert::ext::pkix::SubjectAltName> {
    use x509_cert::der::Decode;

    let ext = x509_find_extension(cert, "2.5.29.17")?;
    x509_cert::ext::pkix::SubjectAltName::from_der(ext.extn_value.as_bytes()).ok()
}

fn x509_subject_common_names(cert: &x509_cert::Certificate) -> Vec<String> {
    let mut names = Vec::new();
    for rdn in cert.tbs_certificate().subject().iter_rdn() {
        for atv in rdn.iter() {
            if atv.oid.to_string() == "2.5.4.3" {
                names.push(attribute_value(atv));
            }
        }
    }
    names
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum X509HostSubject {
    Default,
    Always,
    Never,
}

fn x509_subject_email_addresses(cert: &x509_cert::Certificate) -> Vec<String> {
    let mut addresses = Vec::new();
    for rdn in cert.tbs_certificate().subject().iter_rdn() {
        for atv in rdn.iter() {
            if atv.oid.to_string() == "1.2.840.113549.1.9.1" {
                addresses.push(attribute_value(atv));
            }
        }
    }
    addresses
}

struct X509CheckHostOptions {
    subject: X509HostSubject,
    wildcards: bool,
    partial_wildcards: bool,
    multi_label_wildcards: bool,
}

impl Default for X509CheckHostOptions {
    fn default() -> Self {
        Self {
            subject: X509HostSubject::Default,
            wildcards: true,
            partial_wildcards: true,
            multi_label_wildcards: false,
        }
    }
}

/// node's `validateObject`: also a Date, a Map or any other native object, but
/// no array.
unsafe fn is_options_object(value: f64) -> bool {
    let array = JSValue::from_bits(perry_runtime::js_array_is_array(value).to_bits());
    if JSValue::from_bits(value.to_bits()).is_null() || array.as_bool() {
        return false;
    }
    let kind = perry_runtime::builtins::js_value_typeof(value);
    let kind = perry_runtime::value::js_nanbox_string(kind as i64);
    perry_runtime::string::with_string_value_bytes(kind, |kind| kind == b"object") == Some(true)
}

/// The second argument of `checkHost()` and `checkEmail()`. node copies the own
/// properties, then checks them.
unsafe fn x509_check_host_options(args: &[f64]) -> X509CheckHostOptions {
    use perry_runtime::validators;
    let mut options = X509CheckHostOptions::default();
    let argument = ecdh_arg(args, 1);
    if JSValue::from_bits(argument.to_bits()).is_undefined() {
        return options;
    }
    // Every step can allocate, and a getter can run.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let argument = scope.root_nanbox_f64(argument);
    if !is_options_object(argument.get_nanbox_f64()) {
        validators::throw_invalid_arg_type("options", "of type object", argument.get_nanbox_f64());
    }
    // A copy of a key would hold its text or bytes: its options are read in place.
    let copy = if validators::is_key(argument.get_nanbox_f64()) {
        argument
    } else {
        let none = f64::from_bits(JSValue::undefined().bits());
        let argument = argument.get_nanbox_f64();
        scope.root_nanbox_f64(perry_runtime::object::js_object_spread_fresh(
            none, argument, 0,
        ))
    };
    let read = |name: &str| {
        let value = object_field_value(copy.get_nanbox_f64().to_bits(), name.as_bytes());
        scope.root_nanbox_f64(f64::from_bits(value.bits()))
    };
    let subject = read("subject");
    let flags = [
        "wildcards",
        "partialWildcards",
        "multiLabelWildcards",
        "singleLabelSubdomains",
    ]
    .map(|name| (name, read(name)));

    let subject = subject.get_nanbox_f64();
    let given = !JSValue::from_bits(subject.to_bits()).is_undefined();
    if given {
        validators::validate_string(subject, "options.subject");
    }
    let [wildcards, partial_wildcards, multi_label_wildcards, _] = flags.map(|(name, value)| {
        let value = value.get_nanbox_f64();
        let js = JSValue::from_bits(value.to_bits());
        (!js.is_undefined()).then(|| {
            validators::validate_boolean(value, &format!("options.{name}"));
            js.as_bool()
        })
    });
    if given {
        options.subject = match string_from_jsvalue(subject.to_bits()).as_deref() {
            Some("default") => X509HostSubject::Default,
            Some("always") => X509HostSubject::Always,
            Some("never") => X509HostSubject::Never,
            _ => validators::throw_invalid_arg_value(
                "options.subject",
                "is invalid",
                &super::mac::inspected(subject),
            ),
        };
    }
    options.wildcards = wildcards.unwrap_or(options.wildcards);
    options.partial_wildcards = partial_wildcards.unwrap_or(options.partial_wildcards);
    options.multi_label_wildcards = multi_label_wildcards.unwrap_or(options.multi_label_wildcards);
    options
}

fn x509_label_count(value: &str) -> usize {
    value.split('.').filter(|label| !label.is_empty()).count()
}

fn x509_host_suffix_matches(host: &str, suffix: &str, options: &X509CheckHostOptions) -> bool {
    if x509_label_count(suffix) < 2 {
        return false;
    }
    if !host.ends_with(suffix) {
        return false;
    }
    let prefix = &host[..host.len() - suffix.len()];
    if !prefix.ends_with('.') {
        return false;
    }
    let prefix = &prefix[..prefix.len() - 1];
    if prefix.is_empty() {
        return false;
    }
    options.multi_label_wildcards || !prefix.contains('.')
}

fn x509_dns_name_matches(candidate: &str, host: &str, options: &X509CheckHostOptions) -> bool {
    let candidate = candidate.to_ascii_lowercase();
    let host = host.to_ascii_lowercase();
    if candidate == host {
        return true;
    }
    if !options.wildcards {
        return false;
    }

    if let Some(suffix) = candidate.strip_prefix("*.") {
        return x509_host_suffix_matches(&host, suffix, options);
    }

    if !options.partial_wildcards {
        return false;
    }
    let Some((candidate_label, candidate_suffix)) = candidate.split_once('.') else {
        return false;
    };
    let Some((host_label, host_suffix)) = host.split_once('.') else {
        return false;
    };
    if candidate_suffix != host_suffix || x509_label_count(candidate_suffix) < 2 {
        return false;
    }
    let Some(star_index) = candidate_label.find('*') else {
        return false;
    };
    if candidate_label[star_index + 1..].contains('*') {
        return false;
    }
    let prefix = &candidate_label[..star_index];
    let suffix = &candidate_label[star_index + 1..];
    !host_label.is_empty() && host_label.starts_with(prefix) && host_label.ends_with(suffix)
}

fn x509_check_host_value(
    cert: &x509_cert::Certificate,
    name: &str,
    options: &X509CheckHostOptions,
) -> Option<String> {
    use x509_cert::ext::pkix::name::GeneralName;

    let mut saw_dns_san = false;
    if let Some(san) = x509_decoded_subject_alt_name(cert) {
        for general_name in san.0.iter() {
            let GeneralName::DnsName(value) = general_name else {
                continue;
            };
            saw_dns_san = true;
            let candidate = value.as_str();
            if x509_dns_name_matches(candidate, name, options) {
                return Some(candidate.to_string());
            }
        }
    }

    if options.subject == X509HostSubject::Never
        || (saw_dns_san && options.subject != X509HostSubject::Always)
    {
        return None;
    }

    x509_subject_common_names(cert)
        .into_iter()
        .find(|candidate| x509_dns_name_matches(candidate, name, options))
}

fn x509_check_email_value(
    cert: &x509_cert::Certificate,
    email: &str,
    subject: X509HostSubject,
) -> Option<String> {
    use x509_cert::ext::pkix::name::GeneralName;

    let mut saw_email_san = false;
    if let Some(san) = x509_decoded_subject_alt_name(cert) {
        for general_name in san.0.iter() {
            let GeneralName::Rfc822Name(value) = general_name else {
                continue;
            };
            saw_email_san = true;
            let candidate = value.as_str();
            if candidate == email {
                return Some(candidate.to_string());
            }
        }
    }

    if subject == X509HostSubject::Never || (saw_email_san && subject != X509HostSubject::Always) {
        return None;
    }

    x509_subject_email_addresses(cert)
        .into_iter()
        .find(|candidate| candidate == email)
}

fn x509_check_ip_value(cert: &x509_cert::Certificate, ip: &str) -> Option<String> {
    use std::net::IpAddr;
    use x509_cert::ext::pkix::name::GeneralName;

    let parsed = ip.parse::<IpAddr>().unwrap_or_else(|_| {
        perry_runtime::fs::validate::throw_type_error_with_code(
            "Invalid name",
            "ERR_INVALID_ARG_VALUE",
        )
    });
    let san = x509_decoded_subject_alt_name(cert)?;
    san.0.iter().find_map(|general_name| {
        let GeneralName::IpAddress(value) = general_name else {
            return None;
        };
        let bytes = value.as_bytes();
        match parsed {
            IpAddr::V4(addr) if bytes == addr.octets().as_slice() => Some(ip.to_string()),
            IpAddr::V6(addr) if bytes == addr.octets().as_slice() => Some(ip.to_string()),
            _ => None,
        }
    })
}

fn x509_extended_key_usage(cert: &x509_cert::Certificate) -> Option<Vec<String>> {
    use x509_cert::der::Decode;

    let ext = x509_find_extension(cert, "2.5.29.37")?;
    let key_usage =
        x509_cert::ext::pkix::ExtendedKeyUsage::from_der(ext.extn_value.as_bytes()).ok()?;
    let usages: Vec<String> = key_usage.0.iter().map(|oid| oid.to_string()).collect();
    if usages.is_empty() {
        None
    } else {
        Some(usages)
    }
}

fn x509_handle_arg(value: f64) -> Option<i64> {
    let bits = value.to_bits();
    if (bits & 0xFFFF_0000_0000_0000) != perry_runtime::value::HANDLE_TAG {
        return None;
    }
    let handle = (bits & 0x0000_FFFF_FFFF_FFFF) as i64;
    crate::common::handle::with_handle::<X509Handle, bool, _>(handle, |_| true)
        .unwrap_or(false)
        .then_some(handle)
}

fn x509_throw_certificate_arg(value: f64) -> ! {
    let message = format!(
        "The \"otherCert\" argument must be an instance of X509Certificate. Received {}",
        perry_runtime::fs::validate::describe_received(value)
    );
    perry_runtime::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE")
}

fn x509_name_der(name: &x509_cert::name::Name) -> Option<Vec<u8>> {
    use x509_cert::der::Encode;

    name.to_der().ok()
}

fn x509_check_issued_value(cert: &x509_cert::Certificate, issuer: &x509_cert::Certificate) -> bool {
    use x509_cert::der::Encode;

    let Some(issuer_name) = x509_name_der(cert.tbs_certificate().issuer()) else {
        return false;
    };
    let Some(subject_name) = x509_name_der(issuer.tbs_certificate().subject()) else {
        return false;
    };
    if issuer_name != subject_name {
        return false;
    }

    let Some(alg) = x509_rsa_signature_digest(cert) else {
        return false;
    };
    let Some((_, public_key)) = x509_rsa_public_key(issuer) else {
        return false;
    };
    let Some(signature_bytes) = cert.signature().as_bytes() else {
        return false;
    };
    let Ok(signature) =
        RsaPkcs1v15Signature::from_bytes_with_max_len(signature_bytes, RSA_MAX_SIGNATURE_LEN)
    else {
        return false;
    };
    let Ok(tbs_der) = cert.tbs_certificate().to_der() else {
        return false;
    };

    verify_rsa_data(alg, public_key, &tbs_der, &signature)
}

fn x509_string_f64(s: &str) -> f64 {
    let ptr = js_string_from_bytes(s.as_ptr(), s.len() as u32);
    f64::from_bits(JSValue::string_ptr(ptr).bits())
}

unsafe fn x509_string_array_f64(items: &[String]) -> f64 {
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let arr = scope.root_raw_mut_ptr(perry_runtime::js_array_alloc(items.len() as u32));
    for item in items {
        let s = scope.root_raw_mut_ptr(js_string_from_bytes(item.as_ptr(), item.len() as u32));
        let grown = perry_runtime::js_array_push(
            arr.get_raw_mut_ptr(),
            JSValue::string_ptr(s.get_raw_mut_ptr()),
        );
        arr.set_raw_mut_ptr(grown);
    }
    nanbox_ptr(arr.get_raw_mut_ptr::<perry_runtime::ArrayHeader>())
}

fn x509_time_millis(time: &x509_cert::time::Time) -> f64 {
    time.to_date_time().unix_duration().as_millis() as f64
}

fn x509_der_to_pem(der: &[u8]) -> String {
    let b64 = perry_base64::engine::general_purpose::STANDARD.encode(der);
    let mut pem = String::from("-----BEGIN CERTIFICATE-----\n");
    for chunk in b64.as_bytes().chunks(64) {
        pem.push_str(std::str::from_utf8(chunk).unwrap_or(""));
        pem.push('\n');
    }
    pem.push_str("-----END CERTIFICATE-----\n");
    pem
}

fn x509_public_key_pem(spki_der: &[u8]) -> String {
    let b64 = perry_base64::engine::general_purpose::STANDARD.encode(spki_der);
    let mut pem = String::from("-----BEGIN PUBLIC KEY-----\n");
    for chunk in b64.as_bytes().chunks(64) {
        pem.push_str(std::str::from_utf8(chunk).unwrap_or(""));
        pem.push('\n');
    }
    pem.push_str("-----END PUBLIC KEY-----\n");
    pem
}

unsafe fn x509_public_key_value(handle: &X509Handle) -> f64 {
    use x509_cert::der::Encode;

    let spki_der = match handle
        .cert
        .tbs_certificate()
        .subject_public_key_info()
        .to_der()
    {
        Ok(der) => der,
        Err(_) => return nanbox_undefined(),
    };
    let pem = x509_public_key_pem(&spki_der);
    let pem = curve25519_surrogate_from_pem(&pem).map_or(pem, |(surrogate, _)| surrogate);
    let ptr = js_string_from_bytes(pem.as_ptr(), pem.len() as u32);
    if let Some(asym_type) = classify_public_key_surrogate(&pem) {
        mark_keyobject_string(ptr, KeyKind::Public, asym_type);
    }
    f64::from_bits(JSValue::string_ptr(ptr).bits())
}

fn x509_signature_algorithm_oid(cert: &x509_cert::Certificate) -> String {
    cert.signature_algorithm().oid.to_string()
}

fn x509_signature_algorithm_name(cert: &x509_cert::Certificate) -> Option<&'static str> {
    match x509_signature_algorithm_oid(cert).as_str() {
        "1.2.840.113549.1.1.5" => Some("sha1WithRSAEncryption"),
        "1.2.840.113549.1.1.11" => Some("sha256WithRSAEncryption"),
        "1.2.840.113549.1.1.12" => Some("sha384WithRSAEncryption"),
        "1.2.840.113549.1.1.13" => Some("sha512WithRSAEncryption"),
        "1.2.840.10045.4.3.2" => Some("ecdsa-with-SHA256"),
        "1.2.840.10045.4.3.3" => Some("ecdsa-with-SHA384"),
        "1.2.840.10045.4.3.4" => Some("ecdsa-with-SHA512"),
        _ => None,
    }
}

fn x509_rsa_signature_digest(cert: &x509_cert::Certificate) -> Option<RsaDigestKind> {
    match cert.signature_algorithm().oid.to_string().as_str() {
        "1.2.840.113549.1.1.11" => Some(RsaDigestKind::Sha256),
        "1.2.840.113549.1.1.12" => Some(RsaDigestKind::Sha384),
        "1.2.840.113549.1.1.13" => Some(RsaDigestKind::Sha512),
        _ => None,
    }
}

fn x509_rsa_public_key(cert: &x509_cert::Certificate) -> Option<(Vec<u8>, RsaPublicKey)> {
    use x509_cert::der::Encode;

    let spki_der = cert
        .tbs_certificate()
        .subject_public_key_info()
        .to_der()
        .ok()?;
    let pem = x509_public_key_pem(&spki_der);
    let public_key = parse_rsa_public_key_pem(&pem)?;
    Some((spki_der, public_key))
}

fn x509_bool_f64(value: bool) -> f64 {
    const TAG_FALSE: u64 = 0x7FFC_0000_0000_0003;
    const TAG_TRUE: u64 = 0x7FFC_0000_0000_0004;

    f64::from_bits(if value { TAG_TRUE } else { TAG_FALSE })
}

enum X509PkeyKind {
    Public,
    Private(u8),
    Secret,
}

unsafe fn x509_pkey_kind(value: f64) -> Option<X509PkeyKind> {
    let bits = value.to_bits();
    let js = JSValue::from_bits(bits);
    if let Some((kind, asym_type)) = perry_runtime::string::asymmetric_key_meta(value) {
        return Some(if kind == 2 {
            X509PkeyKind::Private(asym_type)
        } else {
            X509PkeyKind::Public
        });
    }
    if js.is_pointer() {
        let addr = bits & 0x0000_FFFF_FFFF_FFFF;
        if addr >= 0x1000 && perry_runtime::buffer::is_secret_key(addr as usize) {
            return Some(X509PkeyKind::Secret);
        }
    }
    None
}

fn throw_x509_pkey_type_error(value: f64) -> ! {
    let message = format!(
        "The \"pkey\" argument must be an instance of KeyObject. Received {}",
        perry_runtime::fs::validate::describe_received(value)
    );
    perry_runtime::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_TYPE")
}

fn throw_x509_pkey_value_error(kind: u8) -> ! {
    let received = if kind == 2 {
        "PrivateKeyObject {}"
    } else {
        "KeyObject {}"
    };
    let message = format!("The argument 'pkey' is invalid. Received {received}");
    perry_runtime::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_VALUE")
}

fn throw_x509_pkey_value_error_typed(kind: X509PkeyKind) -> ! {
    let received = match kind {
        X509PkeyKind::Public => "PublicKeyObject {}",
        X509PkeyKind::Private(_) => "PrivateKeyObject {}",
        X509PkeyKind::Secret => "SecretKeyObject {}",
    };
    let message = format!("The argument 'pkey' is invalid. Received {received}");
    perry_runtime::fs::validate::throw_type_error_with_code(&message, "ERR_INVALID_ARG_VALUE")
}

unsafe fn x509_verify_value(handle: &X509Handle, args: &[f64]) -> f64 {
    use x509_cert::der::Encode;

    let key_value = args
        .first()
        .copied()
        .unwrap_or_else(|| f64::from_bits(JSValue::undefined().bits()));
    let Some((kind, _asym_type)) = perry_runtime::string::asymmetric_key_meta(key_value) else {
        throw_x509_pkey_type_error(key_value);
    };
    if kind != 1 {
        throw_x509_pkey_value_error(kind);
    }

    let alg = match x509_rsa_signature_digest(&handle.cert) {
        Some(alg) => alg,
        None => return js_bool(false),
    };
    let pem = crypto_key_input_to_public_pem(key_value, KeyArg::PUBLIC);
    let public_key = match parse_rsa_public_key_pem(&pem) {
        Some(key) => key,
        None => return js_bool(false),
    };
    let tbs_der = match handle.cert.tbs_certificate().to_der() {
        Ok(der) => der,
        Err(_) => return js_bool(false),
    };
    let signature = match handle.cert.signature().as_bytes().and_then(|bytes| {
        RsaPkcs1v15Signature::from_bytes_with_max_len(bytes, RSA_MAX_SIGNATURE_LEN).ok()
    }) {
        Some(signature) => signature,
        None => return js_bool(false),
    };
    js_bool(verify_rsa_data(alg, public_key, &tbs_der, &signature))
}

unsafe fn x509_check_private_key_value(handle: &X509Handle, args: &[f64]) -> f64 {
    let key_value = args
        .first()
        .copied()
        .unwrap_or_else(|| f64::from_bits(JSValue::undefined().bits()));
    let kind = match x509_pkey_kind(key_value) {
        Some(kind) => kind,
        None => throw_x509_pkey_type_error(key_value),
    };
    let X509PkeyKind::Private(asym_type) = kind else {
        throw_x509_pkey_value_error_typed(kind);
    };
    if asym_type != 1 {
        return js_bool(x509_public_key_matches(handle, key_value));
    }

    let pem = crypto_key_input_to_private_pem(key_value, KeyArg::PRIVATE);
    let private_key = match parse_rsa_private_key_pem(&pem) {
        Some(key) => key,
        None => return js_bool(false),
    };
    let cert_public_key = match x509_rsa_public_key(&handle.cert) {
        Some((_, key)) => key,
        None => return js_bool(false),
    };
    let private_public_key = RsaPublicKey::from(&private_key);
    js_bool(
        rsa_n(&cert_public_key) == rsa_n(&private_public_key)
            && rsa_e(&cert_public_key) == rsa_e(&private_public_key),
    )
}

/// node's `X509_check_private_key` for a non-RSA key: the public key derived
/// from the private one equals the certificate's. Both sides go through the
/// one conversion `createPublicKey` uses, so equal keys give equal strings.
unsafe fn x509_public_key_matches(handle: &X509Handle, private_key: f64) -> bool {
    use x509_cert::der::Encode;

    let Ok(spki_der) = handle
        .cert
        .tbs_certificate()
        .subject_public_key_info()
        .to_der()
    else {
        return false;
    };
    let cert_pem = x509_public_key_pem(&spki_der);
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    let private_key = scope.root_nanbox_f64(private_key);
    let cert_value = scope.root_nanbox_f64(nanbox_str(js_string_from_bytes(
        cert_pem.as_ptr(),
        cert_pem.len() as u32,
    )));
    let from_key = crypto_key_input_to_public_pem(private_key.get_nanbox_f64(), KeyArg::PUBLIC);
    let from_cert = crypto_key_input_to_public_pem(cert_value.get_nanbox_f64(), KeyArg::PUBLIC);
    from_key == from_cert
}

fn x509_handle_value(handle: Handle) -> f64 {
    perry_runtime::value::js_nanbox_pointer(handle as i64)
}

fn throw_x509_parse_error(message: &str) -> ! {
    let msg = js_string_from_bytes(message.as_ptr(), message.len() as u32);
    perry_runtime::exception::throw_core(perry_runtime::error::CoreError::error(msg))
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn decode_x509_pem(bytes: &[u8]) -> Option<Vec<u8>> {
    const BEGIN: &[u8] = b"-----BEGIN CERTIFICATE-----";
    const END: &[u8] = b"-----END CERTIFICATE-----";

    let start = bytes.strip_prefix(BEGIN)?;
    let end = find_bytes(start, END)?;
    let mut body = Vec::with_capacity(end);
    for &byte in &start[..end] {
        if !matches!(byte, b'\r' | b'\n' | b'\t' | b' ') {
            body.push(byte);
        }
    }
    if body.is_empty() {
        return None;
    }
    perry_base64::engine::general_purpose::STANDARD
        .decode(body)
        .ok()
}

fn complete_der_sequence_len(bytes: &[u8]) -> Option<usize> {
    if bytes.len() < 2 || bytes[0] != 0x30 {
        return None;
    }
    let first_len = bytes[1];
    if first_len & 0x80 == 0 {
        return Some(2 + first_len as usize);
    }

    let len_bytes = (first_len & 0x7f) as usize;
    if len_bytes == 0 || len_bytes > std::mem::size_of::<usize>() || bytes.len() < 2 + len_bytes {
        return None;
    }
    let mut payload_len = 0usize;
    for &byte in &bytes[2..2 + len_bytes] {
        payload_len = payload_len.checked_shl(8)?.checked_add(byte as usize)?;
    }
    (2 + len_bytes).checked_add(payload_len)
}

fn is_complete_der_sequence(bytes: &[u8]) -> bool {
    matches!(complete_der_sequence_len(bytes), Some(len) if len == bytes.len())
}

/// `new crypto.X509Certificate(pem | der)` — parse and register a handle.
/// Accepts a PEM string or a DER Buffer/Uint8Array. Invalid input throws
/// a catchable Error instead of returning an undefined sentinel.
///
/// # Safety
/// `input` must be a live NaN-boxed value.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn js_crypto_x509_new(input: f64) -> f64 {
    use x509_cert::der::{Decode, Encode};
    perry_runtime::validators::validate_string_or_buffer_view(
        input,
        "buffer",
        "of type string or an instance of Buffer, TypedArray, or DataView",
    );
    let bytes = argument_bytes(input);
    let der = if bytes.starts_with(b"-----BEGIN") {
        match decode_x509_pem(&bytes) {
            Some(der) if is_complete_der_sequence(&der) => der,
            _ => throw_x509_parse_error("error:0480006C:PEM routines::no start line"),
        }
    } else {
        if !is_complete_der_sequence(&bytes) {
            throw_x509_parse_error("error:0680007B:asn1 encoding routines::header too long");
        }
        bytes
    };
    let cert = match x509_cert::Certificate::from_der(&der) {
        Ok(c) => c,
        Err(_) => throw_x509_parse_error("error:0680007B:asn1 encoding routines::header too long"),
    };
    let der = match cert.to_der() {
        Ok(d) => d,
        Err(_) => throw_x509_parse_error("error:0680007B:asn1 encoding routines::header too long"),
    };
    crate::crypto::install_at_birth();
    let handle: Handle = crate::common::register_reclaimable_handle(X509Handle {
        der,
        cert,
        issuer_certificate: None,
    });
    x509_handle_value(handle)
}

/// Read-only property dispatch for an X509Certificate handle.
pub unsafe fn dispatch_x509_property(handle: i64, property: &str) -> f64 {
    use sha1::Sha1;
    use sha2::{Digest, Sha256, Sha512};
    if matches!(
        property,
        "toString"
            | "toJSON"
            | "toLegacyObject"
            | "checkHost"
            | "checkEmail"
            | "checkIP"
            | "verify"
            | "checkPrivateKey"
            | "checkIssued"
    ) {
        return dispatch_x509_method_property(handle, property);
    }
    // `raw` allocates from the borrowed payload, and a temporary certificate has
    // no other root.
    let scope = perry_runtime::gc::RuntimeHandleScope::new();
    scope.root_nanbox_f64(x509_handle_value(handle));
    let h = match get_handle_mut::<X509Handle>(handle) {
        Some(h) => h,
        None => return nanbox_undefined(),
    };
    let tbs = h.cert.tbs_certificate();
    match property {
        "subject" => x509_string_f64(&x509_format_name(tbs.subject())),
        "issuer" => x509_string_f64(&x509_format_name(tbs.issuer())),
        "validFrom" => x509_string_f64(&format_time(&tbs.validity().not_before)),
        "validTo" => x509_string_f64(&format_time(&tbs.validity().not_after)),
        "validFromDate" => perry_runtime::date_hook_slots::js_date_new_from_timestamp(
            x509_time_millis(&tbs.validity().not_before),
        ),
        "validToDate" => perry_runtime::date_hook_slots::js_date_new_from_timestamp(
            x509_time_millis(&tbs.validity().not_after),
        ),
        "serialNumber" => x509_string_f64(&serial_number(
            h.cert.tbs_certificate().serial_number().as_bytes(),
        )),
        "signatureAlgorithm" => match x509_signature_algorithm_name(&h.cert) {
            Some(value) => x509_string_f64(value),
            None => nanbox_undefined(),
        },
        "signatureAlgorithmOid" => x509_string_f64(&x509_signature_algorithm_oid(&h.cert)),
        "fingerprint" => {
            let digest = Sha1::digest(&h.der);
            x509_string_f64(&colon_hex(&digest))
        }
        "fingerprint256" => {
            let digest = Sha256::digest(&h.der);
            x509_string_f64(&colon_hex(&digest))
        }
        "fingerprint512" => {
            let digest = Sha512::digest(&h.der);
            x509_string_f64(&colon_hex(&digest))
        }
        "subjectAltName" => match subject_alt_name(&h.cert) {
            Some(value) => x509_string_f64(&value),
            None => nanbox_undefined(),
        },
        "keyUsage" => match x509_extended_key_usage(&h.cert) {
            Some(values) => x509_string_array_f64(&values),
            None => nanbox_undefined(),
        },
        "infoAccess" => match info_access(&h.cert, true) {
            Some(entries) => {
                let lines: Vec<_> = entries
                    .iter()
                    .map(|(access, location)| format!("{access}:{location}"))
                    .collect();
                x509_string_f64(&lines.join("\n"))
            }
            None => nanbox_undefined(),
        },
        "ca" => {
            // BasicConstraints (id-ce 2.5.29.19) cA flag.
            x509_bool_f64(x509_basic_constraints_ca(&h.cert))
        }
        "raw" => {
            let buf = alloc_buffer_from_slice(&h.der);
            perry_runtime::value::js_nanbox_pointer(buf as i64)
        }
        "publicKey" => x509_public_key_value(h),
        "issuerCertificate" => h
            .issuer_certificate
            .map(x509_handle_value)
            .unwrap_or_else(nanbox_undefined),
        _ => nanbox_undefined(),
    }
}

pub unsafe fn dispatch_x509_method(handle: i64, method: &str, args: &[f64]) -> f64 {
    let h = match get_handle_mut::<X509Handle>(handle) {
        Some(h) => h,
        None => return nanbox_undefined(),
    };
    match method {
        "toString" | "toJSON" => x509_string_f64(&x509_der_to_pem(&h.der)),
        "toLegacyObject" => certificate_object(&h.der),
        "checkHost" => {
            let scope = perry_runtime::gc::RuntimeHandleScope::new();
            let name = scope.root_nanbox_f64(ecdh_arg(args, 0));
            perry_runtime::validators::validate_string(name.get_nanbox_f64(), "name");
            let options = x509_check_host_options(args);
            let name = x509_required_string_arg(&[name.get_nanbox_f64()], "name");
            match x509_check_host_value(&h.cert, &name, &options) {
                Some(value) => x509_string_f64(&value),
                None => nanbox_undefined(),
            }
        }
        "checkEmail" => {
            let scope = perry_runtime::gc::RuntimeHandleScope::new();
            let email = scope.root_nanbox_f64(ecdh_arg(args, 0));
            perry_runtime::validators::validate_string(email.get_nanbox_f64(), "email");
            let subject = x509_check_host_options(args).subject;
            let email = x509_required_string_arg(&[email.get_nanbox_f64()], "email");
            match x509_check_email_value(&h.cert, &email, subject) {
                Some(value) => x509_string_f64(&value),
                None => nanbox_undefined(),
            }
        }
        "checkIP" => match x509_check_ip_value(&h.cert, &x509_required_string_arg(args, "ip")) {
            Some(value) => x509_string_f64(&value),
            None => nanbox_undefined(),
        },
        "verify" => x509_verify_value(h, args),
        "checkPrivateKey" => x509_check_private_key_value(h, args),
        "checkIssued" => {
            let value = args
                .first()
                .copied()
                .unwrap_or_else(|| f64::from_bits(JSValue::undefined().bits()));
            let Some(other_handle) = x509_handle_arg(value) else {
                x509_throw_certificate_arg(value);
            };
            let cert = h.cert.clone();
            let Some(other_cert) =
                get_handle_mut::<X509Handle>(other_handle).map(|other| other.cert.clone())
            else {
                x509_throw_certificate_arg(value);
            };
            js_bool(x509_check_issued_value(&cert, &other_cert))
        }
        _ => nanbox_undefined(),
    }
}

unsafe fn x509_required_string_arg(args: &[f64], arg_name: &str) -> String {
    let value = args
        .first()
        .copied()
        .unwrap_or_else(|| f64::from_bits(JSValue::undefined().bits()));
    perry_runtime::validators::validate_string(value, arg_name);
    string_from_jsvalue(value.to_bits()).unwrap_or_default()
}

pub unsafe fn dispatch_x509_method_property(handle: i64, property: &str) -> f64 {
    let name_bytes: &'static [u8] = match property {
        "toString" => b"toString",
        "toJSON" => b"toJSON",
        "toLegacyObject" => b"toLegacyObject",
        "checkHost" => b"checkHost",
        "checkEmail" => b"checkEmail",
        "checkIP" => b"checkIP",
        "verify" => b"verify",
        "checkPrivateKey" => b"checkPrivateKey",
        "checkIssued" => b"checkIssued",
        _ => return nanbox_undefined(),
    };
    let this_f64 = perry_runtime::value::js_nanbox_pointer(handle as i64);
    unsafe extern "C" {
        fn js_class_method_bind(
            instance: f64,
            method_name_ptr: *const u8,
            method_name_len: usize,
        ) -> f64;
    }
    js_class_method_bind(this_f64, name_bytes.as_ptr(), name_bytes.len())
}

/// Extract the BasicConstraints `cA` flag (default false when absent).
pub(super) fn x509_basic_constraints_ca(cert: &x509_cert::Certificate) -> bool {
    use x509_cert::der::Decode;
    let Some(exts) = cert.tbs_certificate().extensions() else {
        return false;
    };
    for ext in exts.iter() {
        if ext.extn_id.to_string() == "2.5.29.19" {
            if let Ok(bc) =
                x509_cert::ext::pkix::BasicConstraints::from_der(ext.extn_value.as_bytes())
            {
                return bc.ca;
            }
        }
    }
    false
}

#[cfg(any(target_os = "wasi", test))]
pub(super) fn bigint_to_padded_bytes(n: &RsaBigUint, len: usize) -> Vec<u8> {
    let mut bytes = n.to_bytes_be();
    if bytes.len() > len {
        bytes = bytes[bytes.len() - len..].to_vec();
    } else if bytes.len() < len {
        let mut padded = vec![0u8; len - bytes.len()];
        padded.extend_from_slice(&bytes);
        bytes = padded;
    }
    bytes
}

pub(super) fn nanbox_ptr<T>(ptr: *mut T) -> f64 {
    perry_runtime::value::js_nanbox_pointer(ptr as i64)
}

pub(super) unsafe fn string_value(bytes: &[u8]) -> f64 {
    let s = js_string_from_bytes(bytes.as_ptr(), bytes.len() as u32);
    nanbox_str(s)
}
