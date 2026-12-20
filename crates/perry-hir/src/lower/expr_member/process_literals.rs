//! Inline `process.features` literals.
//!
//! Split out of `expr_member.rs` (pure code move).

use crate::ir::Expr;

/// #1378: `process.features` literal. Boolean capability flags Node
/// exposes so libraries can detect what the runtime links in. Perry
/// links its own networking/TLS stack; the values here reflect what
/// the runtime *actually* supports, not what Node would say — readers
/// generally branch on `openssl_is_boringssl` / `quic` / `typescript`
/// rather than rejecting any unrecognised value, so a Perry-honest
/// shape is safer than parroting Node's.
pub(crate) fn process_features_literal() -> Expr {
    fn b(k: &str, v: bool) -> (String, Expr) {
        (k.to_string(), Expr::Bool(v))
    }
    Expr::Object(vec![
        b("inspector", false),
        b("debug", false),
        b("uv", false),
        b("ipv6", true),
        b("tls_alpn", true),
        b("tls_sni", true),
        b("tls_ocsp", true),
        b("tls", true),
        b("openssl_is_boringssl", false),
        b("cached_builtins", false),
        b("require_module", false),
        b("quic", false),
        // Perry compiles TypeScript natively (AOT) — surface as
        // `"transform"` to distinguish from Node's `"strip"` mode.
        (
            "typescript".to_string(),
            Expr::String("transform".to_string()),
        ),
    ])
}
