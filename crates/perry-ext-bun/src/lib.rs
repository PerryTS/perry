//! Perry's native `Bun.Transpiler` and in-memory `Bun.build` (#9602).
//!
//! Both need the same pinned SWC generation the compiler parses with, and
//! living here keeps the bundler out of `perry-runtime`, so apps that never
//! ask for runtime compilation do not carry it. Codegen links this crate
//! (well-known key `perry/bun-transpiler`) whenever a program emits a
//! `js_bun_transpiler_*` / `js_bun_build` call.
#![deny(unsafe_op_in_unsafe_fn)]

mod bun;
