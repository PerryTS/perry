//! The TLS 1.2 sessions that `socket.getSession()` gives out and the `session`
//! option of `tls.connect` takes back.
//!
//! rustls gives out no session and resumes one only under the verifier and the
//! client keys that made it. So what the program gets is a random name for an
//! entry kept here, and a connection that resumes runs under the entry's
//! configuration. Resuming skips the server's certificate, so an entry is
//! offered only to a connection that would make the same checks, and only while
//! the kept certificate still passes them.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use ring::rand::SecureRandom;
use rustls::client::danger::ServerCertVerifier;
use rustls::client::{
    ClientSessionStore, Resumption, Tls12ClientSessionValue, Tls13ClientSessionValue,
};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};

use super::TlsClientConfigData;
use crate::turnloop_tls::TlsSession;

/// As many as an `https.Agent` keeps in Node.
const LIMIT: usize = 100;
/// How long OpenSSL keeps a session.
const IDLE: Duration = Duration::from_secs(7200);

/// What the program holds of a session.
pub(crate) type Text = [u8; 32];

/// The session of one connection.
#[derive(Debug, Default)]
struct Slot(Mutex<Option<Tls12ClientSessionValue>>);

impl Slot {
    fn session(&self) -> MutexGuard<'_, Option<Tls12ClientSessionValue>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl ClientSessionStore for Slot {
    fn set_kx_hint(&self, _: ServerName<'static>, _: rustls::NamedGroup) {}
    fn kx_hint(&self, _: &ServerName<'_>) -> Option<rustls::NamedGroup> {
        None
    }
    fn set_tls12_session(&self, _: ServerName<'static>, session: Tls12ClientSessionValue) {
        *self.session() = Some(session);
    }
    /// Taken, so that a server that refuses it and issues none leaves none here.
    fn tls12_session(&self, _: &ServerName<'_>) -> Option<Tls12ClientSessionValue> {
        self.session().take()
    }
    fn remove_tls12_session(&self, _: &ServerName<'static>) {
        *self.session() = None;
    }
    fn insert_tls13_ticket(&self, _: ServerName<'static>, _: Tls13ClientSessionValue) {}
    fn take_tls13_ticket(&self, _: &ServerName<'static>) -> Option<Tls13ClientSessionValue> {
        None
    }
}

/// What a connection keeps to give out its session.
pub(crate) struct Resumable {
    config: Arc<rustls::ClientConfig>,
    slot: Arc<Slot>,
    text: Option<Text>,
}

impl Resumable {
    pub(crate) fn has_session(&self) -> bool {
        self.slot.session().is_some()
    }
}

/// What decides the checks of a connection.
#[derive(Clone, Copy)]
pub(crate) struct Terms<'a> {
    pub servername: &'a str,
    /// `rejectUnauthorized`.
    pub verify: bool,
    pub data: &'a TlsClientConfigData,
}

struct Kept {
    text: Text,
    servername: String,
    verify: bool,
    data: TlsClientConfigData,
    config: Arc<rustls::ClientConfig>,
    session: Tls12ClientSessionValue,
    peer: Vec<CertificateDer<'static>>,
    used: Instant,
}

impl Kept {
    fn fits(&self, terms: Terms, name: &ServerName<'_>) -> bool {
        self.servername == terms.servername
            && self.verify == terms.verify
            && self.data.checks_as(terms.data)
            && (!self.verify || self.still_verifies(terms.data, name))
    }

    /// Since the handshake a certificate can have expired.
    fn still_verifies(&self, data: &TlsClientConfigData, name: &ServerName<'_>) -> bool {
        let (Some(verifier), Some((leaf, sent))) = (&data.verifier, self.peer.split_first()) else {
            return false;
        };
        verifier
            .verify_server_cert(leaf, sent, name, &[], UnixTime::now())
            .is_ok()
    }
}

/// The one used last is at the back.
static KEPT: Mutex<VecDeque<Kept>> = Mutex::new(VecDeque::new());

fn kept() -> MutexGuard<'static, VecDeque<Kept>> {
    KEPT.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The entry of `text`, moved to the back.
fn used<'a>(kept: &'a mut VecDeque<Kept>, text: &[u8]) -> Option<&'a mut Kept> {
    kept.retain(|it| it.used.elapsed() < IDLE);
    let at = kept.iter().position(|it| it.text == text)?;
    let mut found = kept.remove(at)?;
    found.used = Instant::now();
    kept.push_back(found);
    kept.back_mut()
}

/// A client session that resumes the one of the `session` option, if these are
/// its terms, and can give out its own.
pub(crate) fn open(terms: Terms, name: ServerName<'static>) -> Result<TlsSession, String> {
    let offered = &terms.data.session;
    let found = (!offered.is_empty()).then(|| {
        let mut kept = kept();
        let found = used(&mut kept, offered)?;
        found
            .fits(terms, &name)
            .then(|| (found.config.clone(), found.session.clone()))
    });
    let (mut config, session) = match found.flatten() {
        Some((config, session)) => (config, Some(session)),
        None => (
            super::build_client_config(terms.verify, Some(terms.data))?,
            None,
        ),
    };
    let slot = Arc::new(Slot(Mutex::new(session)));
    Arc::make_mut(&mut config).resumption = Resumption::store(slot.clone());
    let mut session = TlsSession::client(config.clone(), name)?;
    session.resumable = Some(Box::new(Resumable {
        config,
        slot,
        text: None,
    }));
    Ok(session)
}

/// Keep the session of a connection made under `terms`, for a later
/// [`open`]. `None` when it has none. One with a `checkServerIdentity` gets a
/// name without an entry: nothing here can tell whether the next function is
/// the same.
pub(crate) fn keep(connection: &mut TlsSession, terms: Terms) -> Option<Text> {
    let peer = connection.peer_certificates()?;
    let resumable = connection.resumable.as_deref_mut()?;
    let session = resumable.slot.session().clone()?;
    let text = match resumable.text {
        Some(text) => text,
        None => {
            let mut text = Text::default();
            ring::rand::SystemRandom::new().fill(&mut text).ok()?;
            *resumable.text.insert(text)
        }
    };
    let mut kept = kept();
    if terms.data.custom_identity || used(&mut kept, &text).is_some() {
        return Some(text);
    }
    if kept.len() == LIMIT {
        kept.pop_front();
    }
    let mut data = terms.data.clone();
    data.drop_verifier();
    kept.push_back(Kept {
        text,
        servername: terms.servername.to_owned(),
        verify: terms.verify,
        data,
        config: resumable.config.clone(),
        session,
        peer: peer.into_iter().map(CertificateDer::from).collect(),
        used: Instant::now(),
    });
    Some(text)
}

#[cfg(test)]
#[path = "sessions_tests.rs"]
mod tests;
