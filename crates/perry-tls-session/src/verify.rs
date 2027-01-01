//! Whether to trust a peer's certificate, decided as Node decides it. Every TLS
//! client and server of Perry asks here, so that none is more lenient.

mod node_verifier;
pub mod openssl_chain;
pub mod permissive;

use node_verifier::node_cause;
pub use node_verifier::{NodeVerifier, certificate_common_name, name_mismatch};
use turnloop_tls::rustls::{self, crypto::WebPkiSupportedAlgorithms};

fn signature_algorithms() -> WebPkiSupportedAlgorithms {
    crate::client::SIGNATURE_ALGORITHMS
}

/// Node's code and text for the alert of a peer that refused the handshake.
fn alert_of_node(alert: rustls::AlertDescription) -> Option<(&'static str, &'static str)> {
    use rustls::AlertDescription::*;
    Some(match alert {
        NoApplicationProtocol => (
            "ERR_SSL_TLSV1_ALERT_NO_APPLICATION_PROTOCOL",
            "tlsv1 alert no application protocol",
        ),
        ProtocolVersion => (
            "ERR_SSL_TLSV1_ALERT_PROTOCOL_VERSION",
            "tlsv1 alert protocol version",
        ),
        CertificateRequired => (
            "ERR_SSL_TLSV13_ALERT_CERTIFICATE_REQUIRED",
            "tlsv13 alert certificate required",
        ),
        _ => return None,
    })
}

/// Node's `err.code` for a failed handshake.
pub fn node_code(error: &rustls::Error) -> &'static str {
    use rustls::{Error, PeerIncompatible::*};
    if let Error::AlertReceived(alert) = error
        && let Some((code, _)) = alert_of_node(*alert)
    {
        return code;
    }
    match error {
        Error::NoCertificatesPresented => "ERR_SSL_PEER_DID_NOT_RETURN_A_CERTIFICATE",
        Error::PeerIncompatible(
            Tls12NotOffered | Tls12NotOfferedOrEnabled | SupportedVersionsExtensionRequired,
        ) => "ERR_SSL_UNSUPPORTED_PROTOCOL",
        Error::NoApplicationProtocol => "ERR_SSL_NO_APPLICATION_PROTOCOL",
        _ => match (node_cause(error), name_mismatch(error)) {
            (Some((code, _)), _) => code,
            (None, Some(mismatch)) => turnloop_tls::node_error_code(&mismatch.error),
            (None, None) => turnloop_tls::node_error_code(error),
        },
    }
}

/// Node's text for it, or that of rustls when Node has no such failure.
pub fn node_text(error: &rustls::Error) -> String {
    if let Some((_, text)) = node_cause(error) {
        return text.to_owned();
    }
    match error {
        rustls::Error::NoApplicationProtocol => return "no application protocol".to_owned(),
        rustls::Error::AlertReceived(alert) => {
            if let Some((_, text)) = alert_of_node(*alert) {
                return text.to_owned();
            }
        }
        _ => {}
    }
    let error = name_mismatch(error).map_or(error, |mismatch| &mismatch.error);
    let reason = match error {
        rustls::Error::InvalidCertificate(rustls::CertificateError::NotValidForNameContext {
            expected,
            presented,
        }) => altname_reason(expected, presented),
        _ => None,
    };
    reason.map_or_else(
        || error.to_string(),
        |reason| format!("Hostname/IP does not match certificate's altnames: {reason}"),
    )
}

/// The reason Node's `tls.checkServerIdentity` gives for a name the certificate
/// does not cover, rebuilt from the names rustls reports. `presented` holds
/// webpki's `Debug` form of each subjectAltName entry (`DnsName("a")`,
/// `IpAddress(1.2.3.4)`, `UniformResourceIdentifier("u")`); Node lists them in
/// OpenSSL's `subjectaltname` spelling. An entry webpki keeps no value for (an
/// email address, a directory name) is left out. `None` when Node's reason
/// names the subject CN (a certificate without a DNS name), which rustls does
/// not report.
fn altname_reason(
    expected: &rustls::pki_types::ServerName<'_>,
    presented: &[String],
) -> Option<String> {
    let inner = |name: &str, head: &str| {
        let rest = name.strip_prefix(head)?;
        rest.strip_suffix("\")")
            .or_else(|| rest.strip_suffix(')'))
            .map(str::to_owned)
    };
    let (mut has_dns, mut ips, mut altnames) = (false, Vec::new(), Vec::new());
    for name in presented {
        if let Some(host) = inner(name, "DnsName(\"") {
            has_dns = true;
            altnames.push(format!("DNS:{host}"));
        } else if let Some(ip) = inner(name, "IpAddress(") {
            // OpenSSL prints an IPv6 SAN as eight `%X` groups; Node's IP list
            // holds the canonical form.
            match ip.parse::<std::net::IpAddr>() {
                Ok(std::net::IpAddr::V6(v6)) => {
                    let groups: Vec<String> =
                        v6.segments().iter().map(|g| format!("{g:X}")).collect();
                    altnames.push(format!("IP Address:{}", groups.join(":")));
                    ips.push(v6.to_string());
                }
                _ => {
                    altnames.push(format!("IP Address:{ip}"));
                    ips.push(ip);
                }
            }
        } else if let Some(uri) = inner(name, "UniformResourceIdentifier(\"") {
            altnames.push(format!("URI:{uri}"));
        }
    }
    match expected {
        rustls::pki_types::ServerName::IpAddress(ip) => Some(format!(
            "IP: {} is not in the cert's list: {}",
            std::net::IpAddr::from(*ip),
            ips.join(", ")
        )),
        rustls::pki_types::ServerName::DnsName(host) if has_dns => Some(format!(
            "Host: {}. is not in the cert's altnames: {}",
            // Node drops a fully qualified name's own dot before adding one.
            host.as_ref().trim_end_matches('.'),
            altnames.join(", ")
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustls::pki_types::ServerName;

    // Node 26.12.1 on a leaf with SANs DNS:localhost, IP:10.0.0.1, IP:::1,
    // URI:spiffe://x/y, email:a@b.c (webpki reports the email as `Unsupported`).
    #[test]
    fn altname_reason_is_node_check_server_identity_text() {
        let presented: Vec<String> = [
            "DnsName(\"localhost\")",
            "IpAddress(10.0.0.1)",
            "IpAddress(0::1)",
            "UniformResourceIdentifier(\"spiffe://x/y\")",
            "Unsupported(0x01)",
        ]
        .map(str::to_string)
        .to_vec();
        let dns = ServerName::try_from("example.com").unwrap();
        assert_eq!(
            altname_reason(&dns, &presented).unwrap(),
            "Host: example.com. is not in the cert's altnames: DNS:localhost, \
             IP Address:10.0.0.1, IP Address:0:0:0:0:0:0:0:1, URI:spiffe://x/y"
        );
        let ip = ServerName::try_from("127.0.0.1").unwrap();
        assert_eq!(
            altname_reason(&ip, &presented).unwrap(),
            "IP: 127.0.0.1 is not in the cert's list: 10.0.0.1, ::1"
        );
        // Node names the subject CN here; rustls does not report it.
        assert_eq!(
            altname_reason(&dns, &["IpAddress(10.0.0.1)".to_string()]),
            None
        );
    }
}
