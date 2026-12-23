//! Compatibility keys for actual Agent Socket edges.
//!
//! There is no physical connection pool here. The Agent's lists (`agent::pool`)
//! own active and free Socket objects. Framing parks one only after a complete
//! reusable response; the timeout the Agent gives it, peer EOF or unsolicited
//! data releases it.

use perry_ffi::Handle;

/// Which connections are interchangeable. Anything that changes the peer, the
/// TLS identity, or the agent that owns the socket separates them.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct PoolKey {
    pub(crate) agent: Handle,
    pub(crate) https: bool,
    pub(crate) host: String,
    pub(crate) port: u16,
    pub(crate) proxy: Option<String>,
    pub(crate) tls: u64,
}
