//! What the `SNICallback` and the `ALPNCallback` of a server chose for one
//! client.
//!
//! They run when a client of the same process starts, before the server has a
//! connection. So the client carries the choice, and the connection between the
//! same two addresses takes it when it reads the ClientHello.

use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, Weak};
use std::thread::ThreadId;

use super::*;

/// The server's end and the client's.
pub(super) type Ends = [(IpAddr, u16); 2];

pub(super) fn ends(server: SocketAddr, client: SocketAddr) -> Ends {
    // A server on "::" sees an IPv4 client under a mapped address.
    [server, client].map(|it| (it.ip().to_canonical(), it.port()))
}

#[derive(Debug)]
pub struct Choice {
    id: u64,
    server: Arc<ServerTls>,
    servername: String,
    /// `None` leaves the contexts of the server in charge; an error fails the
    /// handshake.
    context: Mutex<Result<Option<Arc<Context>>, String>>,
    ends: OnceLock<Ends>,
}

/// Those that no connection took yet. Each lives as long as its client.
static WAITING: Mutex<Vec<Weak<Choice>>> = Mutex::new(Vec::new());

/// Handed over by the callbacks to the client that starts on this thread.
static STARTING: Mutex<Vec<(ThreadId, Arc<Choice>)>> = Mutex::new(Vec::new());

impl Choice {
    pub fn new(server: Arc<ServerTls>, servername: String) -> Arc<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let choice = Arc::new(Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            server,
            servername,
            context: Mutex::new(Ok(None)),
            ends: OnceLock::new(),
        });
        let mut waiting = WAITING.lock().unwrap();
        waiting.retain(|it| it.strong_count() > 0);
        waiting.push(Arc::downgrade(&choice));
        choice
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    /// `None` once the connection took it: an answer after that is too late.
    pub fn find(id: u64) -> Option<Arc<Self>> {
        let waiting = WAITING.lock().unwrap();
        let mut live = waiting.iter().filter_map(Weak::upgrade);
        live.find(|it| it.id == id)
    }

    /// Serves this one connection the certificate of a context. Its versions do
    /// not count, and without a certificate nothing of it does.
    pub fn set_context(&self, options: ServerOptions) -> Result<(), OptionError> {
        let context = self.server.context(ServerOptions {
            version_mask: 0,
            ..options
        })?;
        *self.context.lock().unwrap() = Ok(context.selected_by_name().map(Arc::new));
        Ok(())
    }

    pub fn fail(&self, message: String) {
        *self.context.lock().unwrap() = Err(message);
    }

    pub fn failure(&self) -> Option<String> {
        self.context.lock().unwrap().as_ref().err().cloned()
    }

    /// Gives it to the client whose start ran the callbacks.
    pub fn hand_over(self: Arc<Self>) {
        let thread = std::thread::current().id();
        STARTING.lock().unwrap().push((thread, self));
    }

    pub(crate) fn take_started() -> Option<Arc<Self>> {
        let thread = std::thread::current().id();
        let mut starting = STARTING.lock().unwrap();
        let at = starting.iter().position(|(it, _)| *it == thread)?;
        Some(starting.swap_remove(at).1)
    }

    /// The client is connected. Tell before its ClientHello leaves.
    pub(crate) fn connected(&self, local: SocketAddr, peer: SocketAddr) {
        let _ = self.ends.set(ends(peer, local));
    }

    pub(super) fn claim(server: &Arc<ServerTls>, ends: &Ends) -> Option<Arc<Self>> {
        let mut waiting = WAITING.lock().unwrap();
        let at = waiting.iter().position(|it| {
            it.upgrade()
                .is_some_and(|it| it.ends.get() == Some(ends) && Arc::ptr_eq(&it.server, server))
        })?;
        waiting.swap_remove(at).upgrade()
    }

    pub(super) fn servername(&self) -> &str {
        &self.servername
    }

    pub(super) fn context(&self) -> Result<Option<Arc<Context>>, String> {
        self.context.lock().unwrap().clone()
    }
}
