//! Staticlib wrapper for `perry-stdlib` (#5422). See `perry-runtime-static`'s
//! lib.rs for the rationale. `[lib] name = "perry_stdlib"` keeps the canonical
//! `libperry_stdlib.a` / `perry_stdlib.lib` output basename, and depending on
//! `perry-stdlib` links its full object code (including the runtime symbols it
//! re-bundles via its own `perry-runtime` / `perry-updater` deps) into the
//! archive.
//!
//! The wrappers named below are in the archive too, so that they share the one
//! copy of every static with the stdlib (see `Cargo.toml`).

#![forbid(unsafe_code)]

extern crate perry_ext_bcrypt;
extern crate perry_ext_http;
extern crate perry_ext_net;
extern crate perry_ext_ws;
extern crate perry_ext_zlib;
extern crate perry_stdlib;
