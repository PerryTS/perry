//! Keying material of one connection (RFC 5705, RFC 8446 section 7.5).
//!
//! rustls 0.23 exports it only from its buffered connections. An unbuffered one
//! gives the secret to the configuration's key log, so each session has a key
//! log of its own, which nothing else reads, and derives the value here with the
//! functions of the negotiated cipher suite. TLS 1.2 also needs the server's
//! random, which only the ServerHello carries.

use std::sync::{Arc, OnceLock};

use turnloop_tls::rustls::{
    self, SupportedCipherSuite, Tls12CipherSuite, Tls13CipherSuite,
    crypto::tls13::{HkdfExpander, OkmBlock},
};

const RECORD_HANDSHAKE: u8 = 22;
const SERVER_HELLO: u8 = 2;
/// Message type, length and version, before the random.
const BEFORE_RANDOM: usize = 6;
const RANDOM_END: usize = BEFORE_RANDOM + 32;

/// Why there is no value, with the code and text of Node.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportError {
    NotSecure,
    IllegalLabel,
    InvalidArgument,
    Internal,
}

impl ExportError {
    pub fn code(self) -> &'static str {
        match self {
            Self::NotSecure => "ERR_TLS_INVALID_STATE",
            Self::IllegalLabel => "ERR_SSL_TLS_ILLEGAL_EXPORTER_LABEL",
            Self::InvalidArgument => "ERR_SSL_PASSED_INVALID_ARGUMENT",
            Self::Internal => "ERR_SSL_INTERNAL_ERROR",
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::NotSecure => "TLS socket connection must be securely established",
            Self::IllegalLabel => "error:0A00016F:SSL routines::tls illegal exporter label",
            Self::InvalidArgument => "error:0A080106:SSL routines::passed invalid argument",
            Self::Internal => "error:0A0C0103:SSL routines::internal error",
        }
    }
}

struct Secret {
    client_random: Vec<u8>,
    /// The TLS 1.2 master secret or the TLS 1.3 exporter secret.
    bytes: Vec<u8>,
}

#[derive(Default)]
struct Log(OnceLock<Secret>);

impl std::fmt::Debug for Log {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Log")
    }
}

impl rustls::KeyLog for Log {
    fn log(&self, label: &str, client_random: &[u8], secret: &[u8]) {
        if self.will_log(label) {
            let _ = self.0.set(Secret {
                client_random: client_random.to_vec(),
                bytes: secret.to_vec(),
            });
        }
    }

    fn will_log(&self, label: &str) -> bool {
        matches!(label, "CLIENT_RANDOM" | "EXPORTER_SECRET")
    }
}

enum ServerRandom {
    /// The server's first records.
    Pending(Vec<u8>),
    Done(Option<[u8; 32]>),
}

/// What one session needs to export keying material.
pub struct Exporter {
    log: Arc<Log>,
    server_random: ServerRandom,
}

impl Default for Exporter {
    fn default() -> Self {
        Self {
            log: Arc::default(),
            server_random: ServerRandom::Pending(Vec::new()),
        }
    }
}

impl Exporter {
    /// `config` becomes the configuration of this session alone.
    pub fn client(config: &mut Arc<rustls::ClientConfig>) -> Self {
        let exporter = Self::default();
        Arc::make_mut(config).key_log = exporter.log.clone();
        exporter
    }

    /// `config` becomes the configuration of this session alone.
    pub fn server(config: &mut Arc<rustls::ServerConfig>) -> Self {
        let exporter = Self::default();
        Arc::make_mut(config).key_log = exporter.log.clone();
        exporter
    }

    /// Show the bytes the server sends, in order.
    pub fn server_sent(&mut self, bytes: &[u8]) {
        let ServerRandom::Pending(seen) = &mut self.server_random else {
            return;
        };
        seen.extend_from_slice(bytes);
        if let Some(random) = server_random(seen) {
            self.server_random = ServerRandom::Done(random);
        }
    }

    /// `length` bytes for `label` and `context`. `suite` is the negotiated one,
    /// once the handshake is done.
    pub fn export(
        &self,
        suite: Option<SupportedCipherSuite>,
        length: usize,
        label: &[u8],
        context: Option<&[u8]>,
    ) -> Result<Vec<u8>, ExportError> {
        let (Some(suite), Some(secret)) = (suite, self.log.0.get()) else {
            return Err(ExportError::NotSecure);
        };
        match suite {
            SupportedCipherSuite::Tls12(suite) => {
                let ServerRandom::Done(Some(server_random)) = &self.server_random else {
                    return Err(ExportError::Internal);
                };
                export_tls12(suite, secret, server_random, length, label, context)
            }
            SupportedCipherSuite::Tls13(suite) => {
                export_tls13(suite, &secret.bytes, length, label, context.unwrap_or(&[]))
            }
        }
    }
}

/// `None` while more bytes are needed.
fn server_random(records: &[u8]) -> Option<Option<[u8; 32]>> {
    let mut message = Vec::with_capacity(RANDOM_END);
    let mut at = 0;
    loop {
        let header = records.get(at..at + 5)?;
        let end = at + 5 + usize::from(u16::from_be_bytes([header[3], header[4]]));
        if header[0] == RECORD_HANDSHAKE {
            let fragment = &records[at + 5..end.min(records.len())];
            let wanted = RANDOM_END - message.len();
            message.extend_from_slice(&fragment[..fragment.len().min(wanted)]);
        }
        if message.len() == RANDOM_END {
            let random = message[BEFORE_RANDOM..].try_into().ok();
            return Some(random.filter(|_| message[0] == SERVER_HELLO));
        }
        at = end;
    }
}

fn export_tls12(
    suite: &Tls12CipherSuite,
    secret: &Secret,
    server_random: &[u8; 32],
    length: usize,
    label: &[u8],
    context: Option<&[u8]>,
) -> Result<Vec<u8>, ExportError> {
    // The protocol derives its own keys with these.
    let reserved: [&[u8]; 5] = [
        b"client finished",
        b"server finished",
        b"master secret",
        b"extended master secret",
        b"key expansion",
    ];
    if reserved.iter().any(|name| label.starts_with(name)) {
        return Err(ExportError::IllegalLabel);
    }
    let mut seed = [&secret.client_random[..], server_random].concat();
    if let Some(context) = context {
        let length = u16::try_from(context.len()).map_err(|_| ExportError::InvalidArgument)?;
        seed.extend_from_slice(&length.to_be_bytes());
        seed.extend_from_slice(context);
    }
    let mut out = vec![0; length];
    suite
        .prf_provider
        .for_secret(&mut out, &secret.bytes, label, &seed);
    Ok(out)
}

fn export_tls13(
    suite: &Tls13CipherSuite,
    secret: &[u8],
    length: usize,
    label: &[u8],
    context: &[u8],
) -> Result<Vec<u8>, ExportError> {
    let hash = suite.common.hash_provider;
    let expander = |secret: &[u8]| suite.hkdf_provider.expander_for_okm(&OkmBlock::new(secret));
    let mut derived = vec![0; hash.output_len()];
    expand_label(
        &*expander(secret),
        label,
        hash.hash(&[]).as_ref(),
        &mut derived,
    )?;
    let expander = expander(&derived);
    if length > 255 * expander.hash_len() {
        return Err(ExportError::Internal);
    }
    let mut out = vec![0; length];
    expand_label(
        &*expander,
        b"exporter",
        hash.hash(context).as_ref(),
        &mut out,
    )?;
    Ok(out)
}

/// `HKDF-Expand-Label` of RFC 8446.
fn expand_label(
    expander: &dyn HkdfExpander,
    label: &[u8],
    context: &[u8],
    out: &mut [u8],
) -> Result<(), ExportError> {
    const PREFIX: &[u8] = b"tls13 ";
    let label_len =
        u8::try_from(PREFIX.len() + label.len()).map_err(|_| ExportError::IllegalLabel)?;
    let length = u16::try_from(out.len()).map_err(|_| ExportError::Internal)?;
    let context_len = u8::try_from(context.len()).map_err(|_| ExportError::Internal)?;
    expander
        .expand_slice(
            &[
                &length.to_be_bytes(),
                &[label_len],
                PREFIX,
                label,
                &[context_len],
                context,
            ],
            out,
        )
        .map_err(|_| ExportError::Internal)
}

#[cfg(test)]
mod tests;
