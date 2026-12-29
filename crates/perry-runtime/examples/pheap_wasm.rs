//! The page heap's checks on wasm32 as a program of its own, without a
//! compiled TypeScript program (`perry_runtime::pheap::wasm_checks`):
//!
//!     cargo build --release -p perry-runtime --example pheap_wasm --target wasm32-wasip1 \
//!       --no-default-features --features wasm-image-selftest,test-layout-descriptors
//!     wasmtime run -W exceptions=y target/wasm32-wasip1/release/examples/pheap_wasm.wasm
//!
//! `--env PHEAP_VERIFY=1` and `--env PHEAP_POISON=1` must pass as well;
//! `--env PHEAP_SABOTAGE=nostack` and `=remembered` must fail.

#[cfg(target_family = "wasm")]
fn main() {
    perry_runtime::pheap::wasm_checks::run_all();
}

#[cfg(not(target_family = "wasm"))]
fn main() {}
