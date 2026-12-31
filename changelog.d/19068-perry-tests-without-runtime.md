`cargo test -p perry` no longer compiles perry-runtime: the shadow layout
contract tests, the only tests of the compiler that read the runtime's own
definitions, are now in the crate `perry-runtime-contract-tests`. A runtime
change still selects perry's tests in CI.
