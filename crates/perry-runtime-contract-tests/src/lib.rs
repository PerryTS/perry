//! Tests that compare what the compiler knows about the runtime with
//! `perry-runtime` itself. `perry` and `perry-codegen` do not depend on the
//! runtime, so a test that needs both sides lives here.

#[cfg(test)]
mod shadow_layout_contract;
