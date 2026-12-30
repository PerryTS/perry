//! CLI-only helpers for the `perry` binary: dotenv loading, logging, terminal
//! progress, UTC timestamps, and Apple JWT signing.
//!
//! The JWT signing dependency (`p256`) is opt-in, behind `apple-api`.
//!
//! Nothing here may be depended on by a runtime, stdlib or binding crate: a
//! runtime that links `p256` would pay for the CLI's signing path.
#[cfg(feature = "apple-api")]
pub mod apple_jwt;
pub mod compile_line;
#[cfg(any(feature = "publish-cli", test))]
pub mod dotenv;
pub mod help;
pub mod logger;
pub mod paths;
pub mod terminal_progress;
pub mod utc;
