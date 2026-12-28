Code that nothing uses is gone: the old HTTP server module of `perry-stdlib` with its `http-server` feature, the JavaScript emitter of `perry-codegen-js` (its minifier stays), about 160 runtime entry points that no compiled program can reach, functions without a caller, unused dependencies and eight scripts. Compiled programs print the same as before.

For crates outside this repository: `perry_ffi::drop_handle_until` no longer exists; use `drop_handle`.
