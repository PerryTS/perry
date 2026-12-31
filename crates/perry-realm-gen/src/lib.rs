//! The generator of the realm tables. perry-runtime's build script runs it for
//! the runtime's own realm (`realm-v1.json`), perry-realm-table's for the
//! compiler's tables; both read the declarations beside the runtime bodies.
//!
//! It compiles some runtime sources into itself (`include_str!`), so an edit
//! there rebuilds this crate. The types the generator shares with the compiler
//! are in perry-runtime-manifest, which reads no runtime source: only build
//! scripts, the archive analyzer and tests may depend on this crate.

pub mod realm_codegen;
mod realm_exports;
#[cfg(test)]
mod realm_identity_audit;
pub mod realm_json;
pub mod realm_layouts;
#[cfg(test)]
mod realm_owners;
pub mod realm_source;
mod realm_storage;
