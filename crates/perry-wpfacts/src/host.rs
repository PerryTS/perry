//! HOSTSURF H2: host-surface manifests (`host-surface-v1`) as realm
//! declarations of other providers. A loaded manifest is lowered once per
//! compile into `RealmEntry`s of the same type as perry's own realm table
//! (`table`), and every realm lookup reads perry's table first and then the
//! host table (`members::realm_entry`). The interpreter of a declaration
//! (`builtins::effects::run_native`) runs a host member as it runs a
//! realm native; the host-only forms (pools, `is`, `fresh_by_tag`, `global`,
//! `spread`, births) are `effects`'; an interface object's [[Construct]]
//! is `construct`'s. With no manifest there is no host
//! table and every lookup is perry's alone.

pub(crate) mod construct;
pub(crate) mod effects;
pub(crate) mod format;
pub(crate) mod instance_own;
pub(crate) mod legacy;
pub(crate) mod member_store;
pub mod table;
pub(crate) mod verdict;

pub use table::{load, HostTable};

/// The compile's host table while a solve runs on this thread
/// (`FactsConfig::host`; one solve per thread, the solve is single-threaded).
pub(crate) fn current() -> Option<&'static HostTable> {
    table::CURRENT.with(|c| c.get())
}
