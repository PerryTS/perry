# Provenance

Where the adapted sources of this crate come from, and where they differ on purpose.
Read it before you update an adapted file or copy another one. How the component host
uses the crate is in
[the component host](../../docs/src/internals/component-host.md).

The crate adapts WASI contracts and native helpers from Bytecode Alliance Wasmtime
**48.0.5** (packages `wasmtime-wasi`, `wasmtime-wasi-io` and `wasmtime-wasi-http`),
distributed under **Apache-2.0 WITH LLVM-exception**. The full license is in `LICENSE`.
Each adapted file names this document in its header. `wasmtime-wasi-io` is also a
dependency, for its resource contracts; the other two packages are not.

## Adapted sources

| Perry source | Upstream source |
| --- | --- |
| `wit/deps/*.wit` | `wasmtime-wasi/src/p2/wit/deps/*.wit` |
| `src/io/{bindings,impls,poll}.rs` | `wasmtime-wasi-io/src/{bindings,impls,poll}.rs` |
| `src/io/sync_poll.rs` | `wasmtime-wasi/src/p2/poll.rs` |
| `src/io/sync_streams.rs` | `wasmtime-wasi/src/p2/host/io.rs` |
| `src/random.rs` | `wasmtime-wasi/src/random.rs` |
| `src/random/host.rs` | `wasmtime-wasi/src/p2/host/random.rs` |
| `src/clocks/system.rs` | Native clock helpers in `wasmtime-wasi/src/clocks.rs` |
| `src/filesystem.rs`, `src/filesystem/` | `wasmtime-wasi/src/filesystem.rs` and its capability primitives, platform helpers and tests |
| `src/p3/filesystem.rs`, `src/p3/filesystem/host.rs` | Conversions and descriptor forwarding adapted from `wasmtime-wasi/src/p3/filesystem/{mod,host}.rs`; stream/directory ownership uses Turnloop, and signed-time conversion is corrected |
| `src/p3/sockets/conv.rs`, `src/p3/sockets/{tcp,udp,dns}.rs` | Address conversions and interface forwarding adapted from `wasmtime-wasi/src/p3/sockets/{tcp,udp}.rs` and `src/sockets/{mod,ip_name_lookup}.rs`; socket ownership, cancellation, streams and native requests use Turnloop |
| `src/p3/http/{types,options,conv}.rs` | Interface forwarding, request options and conversions adapted from `wasmtime-wasi-http/src/p3/{types,options,mod}.rs`; body ownership, streaming, cancellation and transport use Turnloop |
| `src/p2/filesystem.rs`, `src/p2/host/filesystem*` | `wasmtime-wasi` files with the same paths |
| `src/p2/{network,ip_name_lookup}.rs`, `src/p2/host/{network,instance_network}.rs` | Corresponding `wasmtime-wasi` files and `src/sockets/ip_name_lookup.rs`; address conversions from `src/sockets/mod.rs` |
| `src/sockets/tcp.rs`, `src/sockets/tcp/` | WASI TCP validation, defaults and option semantics from `wasmtime-wasi/src/sockets/{mod,tcp}.rs`; native ownership and I/O are implemented with Turnloop |
| `src/p2/host/{tcp,udp}.rs` | Synchronous forwarding adapted from corresponding `wasmtime-wasi` files; state and I/O use Turnloop |
| `src/p2/stdio.rs`, `src/p2/host/{env,exit}.rs` | `wasmtime-wasi` files with the same paths |
| `src/http/fields.rs`, `src/http/error.rs` | `wasmtime-wasi-http/src/{field_map,error}.rs`; no upstream HTTP transport dependency |
| `src/error.rs`, `src/clocks/datetime.rs` | `wasmtime-wasi/src/error.rs` and timestamp conversions from `src/clocks.rs` |
| `src/pipe.rs` | Memory and closed WASI stream implementations in `wasmtime-wasi/src/p2/pipe.rs` (without Tokio adapters) |
| `src/http/p2/{handlers,error,options}.rs` | `wasmtime-wasi-http/src/p2/{types_impl,error}.rs` and `request_options.rs` |
| `wit/deps/http.wit` | The WIT dependencies of `wasmtime-wasi-http` |

The WASI 0.3 WIT files in `wit-p3/` are unchanged copies;
[`wit-p3/provenance.json`](wit-p3/provenance.json) records their hashes and license.

## Differences from upstream

- **No Tokio.** Timers, sockets, files, HTTP and TLS belong to the Turnloop driver of the
  context. Synchronous bindings wait on native futures with `futures-lite`. No upstream
  HTTP transport, async runtime or worker code is copied.
- **Readiness can fail.** A timer or driver failure traps through poll, block or ready;
  upstream reports readiness. Native I/O errors keep their WASI error code.
- **Signed time.** File and system times use floor seconds and nonnegative nanoseconds,
  so fractional times before the epoch are correct.
- **HTTP error conversion.** The reverse conversion of `response-header-size` returns
  `response-header-size`; upstream returns `request-header-size`.
- **Resolver errors.** Every native lookup failure maps to `name-unresolvable`, as
  upstream does, because the Turnloop result does not say more.
- **WASI 0.2 is 0.2.12.** Guest imports of an earlier 0.2 version link by semver.

## Rules for a change here

- Only owned Rust and native values cross to a driver or worker thread. A Wasmtime
  `Store`, guest memory, a guest callback or a managed address never does.
- Permissions are denied by default and are explicit data: arguments, environment,
  directories, TCP, UDP, DNS and addresses each have their own grant. A DNS grant does
  not grant the address it resolves to.
- Every queue, buffer and task count has a limit. Cleanup has its own task slots, so a
  full task budget cannot stop a resource from closing.
- Dropping a host future cancels its native request. It does not cancel the guest task:
  Wasmtime keeps that task until the `Store` is dropped.
- An interface that is not implemented is not registered; there are no stubs that
  report success.
