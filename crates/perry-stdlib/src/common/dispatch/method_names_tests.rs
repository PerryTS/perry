//! `js_handle_method_missing` turns a call that gave `undefined` into a
//! TypeError when the handle does not list the name. So for every kind it
//! answers for, each name the method dispatcher takes must also be one the
//! property dispatcher gives (#17631). Both are read from the source, which
//! covers `http.Agent`, whose wrapper crate no test here links.
use super::UNIMPLEMENTED_INHERITED;

const ECDH: &str = include_str!("../../crypto/ecdh.rs");
const DH: &str = include_str!("../../crypto/dh.rs");
const X509: &str = include_str!("../../crypto/x509.rs");
const FETCH: &str = include_str!("../../fetch/dispatch.rs");
const DECODER: &str = include_str!("../../string_decoder.rs");
const AGENT: &str = include_str!("../../../../perry-ext-http/src/agent.rs");
const AGENT_SESSIONS: &str = include_str!("../../../../perry-ext-http/src/agent/session_cache.rs");
const METHODS: &str = include_str!("method_dispatch.rs");
const PROPERTIES: &str = include_str!("property_dispatch.rs");

/// The names a captured method calls by: no program writes them.
const INTERNAL: &[&str] = &[
    "deprecated",
    "dhComputeSecret",
    "dhGenerateKeys",
    "dhGetGenerator",
    "dhGetPrime",
    "dhGetPrivateKey",
    "dhGetPublicKey",
];

/// The body of `fn name` in `source`.
fn body<'a>(source: &'a str, name: &str) -> &'a str {
    let at = source
        .find(&format!("fn {name}("))
        .unwrap_or_else(|| panic!("no fn {name}"));
    let rest = &source[at..];
    &rest[..rest.find("\n}\n").expect("the function ends")]
}

/// The names `code` matches on: a string literal in an `a | b`, or before an
/// arm's `=>` or guard.
fn names(code: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut parts = code.split('"');
    let mut before = parts.next().unwrap_or_default();
    while let (Some(name), Some(after)) = (parts.next(), parts.next()) {
        let next = after.trim_start();
        let is_name = !name.is_empty()
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'@');
        if is_name
            && (next.starts_with("=>")
                || next.starts_with('|') && !next.starts_with("||")
                || next.starts_with("if ")
                || before.trim_end().ends_with('|') && !before.trim_end().ends_with("||"))
        {
            out.push(name);
        }
        before = after;
    }
    out.sort_unstable();
    out.dedup();
    out
}

#[test]
fn every_dispatched_method_of_an_answered_kind_reads_as_a_property() {
    let kinds = [
        (
            "Sign",
            body(ECDH, "dispatch_sign"),
            body(ECDH, "dispatch_sign_property"),
        ),
        (
            "Verify",
            body(ECDH, "dispatch_verify"),
            body(ECDH, "dispatch_verify_property"),
        ),
        (
            "ECDH",
            body(ECDH, "ecdh_call"),
            body(ECDH, "dispatch_ecdh_property"),
        ),
        (
            "DiffieHellman",
            body(DH, "dh_call"),
            body(DH, "dispatch_diffie_hellman_property"),
        ),
        (
            "X509Certificate",
            body(X509, "dispatch_x509_method"),
            body(X509, "dispatch_x509_property"),
        ),
        (
            "Request",
            body(FETCH, "dispatch_request_method"),
            body(FETCH, "dispatch_request_property"),
        ),
        (
            "Response",
            body(FETCH, "dispatch_response_method"),
            body(FETCH, "dispatch_response_property"),
        ),
        (
            "FormData",
            body(FETCH, "dispatch_form_data_method"),
            body(FETCH, "dispatch_form_data_property"),
        ),
        (
            "StringDecoder",
            body(DECODER, "dispatch_string_decoder"),
            body(DECODER, "dispatch_string_decoder_property"),
        ),
        (
            "https.Agent",
            body(AGENT_SESSIONS, "call"),
            body(AGENT, "js_ext_http_agent_dispatch_property"),
        ),
        (
            "Agent (hub)",
            body(METHODS, "try_dispatch_external_http_client")
                .split_once("js_ext_http_agent_is_handle")
                .expect("the Agent gate")
                .0,
            body(PROPERTIES, "prop_http_agent"),
        ),
    ];
    let mut unread = Vec::new();
    for (kind, methods, properties) in kinds {
        let (methods, properties) = (names(methods), names(properties));
        assert!(!methods.is_empty(), "{kind}: no method names found");
        unread.extend(
            methods
                .iter()
                .filter(|name| {
                    !properties.contains(name)
                        && !INTERNAL.contains(name)
                        && !UNIMPLEMENTED_INHERITED.contains(name)
                })
                .map(|name| format!("{kind}.{name}")),
        );
    }
    assert!(
        unread.is_empty(),
        "a call of these that returns undefined would throw: {unread:?}"
    );
}
