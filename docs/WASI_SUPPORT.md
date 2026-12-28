# Standalone WASI support (#11375)

Perry's experimental `--target wasi` produces a WASIp2 component with its
runtime and collector in linear memory. It needs a WASI host with WebAssembly
exception handling enabled, and no JavaScript host. This is separate from the
browser `wasm`/`web` targets.

The pinned wasi-sdk 34 build imports **WASI 0.2.12** interfaces. Hosts must
provide the imported members as well as Wasm exception handling; a generic
"Preview 2 supported" claim is insufficient. Wasmtime **48.0.0** is the tested
host. A macOS check with Wasmtime **44.0.0** first required `-W exceptions=y`
and then failed because `wasi:cli/exit@0.2.12`'s `exit-with-code` was missing.

## Target names

| WASI version | `--target` | Also accepted | Output | Run with Wasmtime |
| --- | --- | --- | --- | --- |
| 0.1 (Preview 1) | `wasi --wasi-preview 1` | `wasm32-wasip1`; `wasip1` is deprecated and warns | Core module | `wasmtime run -W exceptions=y app.wasm` |
| 0.2 (Preview 2) | `wasi` (`--wasi-preview 2`, the default) | `wasip2`, `wasm32-wasip2` | Command component | `wasmtime run -W exceptions=y app.wasm` |
| 0.3 (Preview 3) | none yet | `wasip3` and `wasm32-wasip3` fail with an error | | |

`wasm32-wasip1` and `wasm32-wasip2` are the triples wasi-sdk and Rust use. `--wasi-preview` picks the preview for `--target wasi`; a name or triple that
contradicts it is an error, and every spelling in a row builds the same output. Wasmtime
48 enables exception handling by default, so `-W exceptions=y` only matters for
older hosts and is harmless on newer ones.

## Output versus hosting

WASI versions here mean 0.1 (Preview 1), 0.2 (Preview 2), and 0.3
(Preview 3), independently of core WebAssembly proposal support.

| Path | Current contract | Main gap |
| --- | --- | --- |
| Browser `wasm` / `web` output | Core Wasm with Perry's JavaScript bridge | Not standalone WASI; raw Wasm output omits generated async JavaScript |
| WASI 0.1 output | `--target wasi --wasi-preview 1` core modules with bundled stdlib/Node APIs; see [P1 output](WASI_P1_OUTPUT.md) | Networking needs explicit host extensions; wider API/platform qualification |
| WASI 0.1 hosting in native Perry | Operational `node:wasi` over wasmi and wasi-common; all 46 P1 imports dispatch to the provider; Linux x86_64 and macOS ARM64 qualified | Windows qualification, socket grants, scheduling and execution quotas; see [P1 limits](WASI_P1_HOSTING.md#limits) |
| WASI 0.2 output | Command components on Linux/macOS/Windows; synchronous libraries, resources, deferred cleanup and HTTP guests qualified on Linux | Wider library/HTTP platform qualification and final combined packages |
| WASI 0.2 component hosting | Optional native `perry/component` host with typed WIT values, resources, commands, Turnloop providers and HTTP client/server; current Turnloop integration qualified on Linux | Blocking P2 I/O cancellation, current provider qualification on macOS/Windows, released dependencies and final packages |
| WASI 0.3 output | Experimental Promise imports/exports, cooperative cancellation, basic/compound resource ownership and runtime-only public ALS qualified on Linux | Public async CLI and guest future/stream values remain guarded; native 0.3.0 command/runtime output and wider platform/package coverage remain |
| WASI 0.3 hosting | Linux-qualified async Promise bindings, Turnloop 0.3.0 providers, commands and HTTP handlers; Rust persistent driver supports concurrent calls and generic future/stream reads, transfers and producer factories | Broader ownership/platform qualification, released provider dependencies and final packages |

The target here is **0.3.0**: it requires async lifting/lowering, futures and
streams. Version 0.3.1 additionally requires maps and `implements`/`external-id`
annotations. `error-context` remains an experimental Component Model feature;
its rejection is separate from the 0.3.0 completion criteria. See the official
[feature adoption table](https://wasi.dev/releases#component-model-features) and
[candidate features](https://wasi.dev/roadmap#wasi-03).


Perry's existing `perry/plugin` API loads native shared libraries; it does
not load Wasm components. A command component with a `wasi:cli/run` export
also does not provide arbitrary typed plugin exports. See
[the WASI roadmap](WASI_ROADMAP.md) for the proposed hosting and reusable
component contracts, their priorities, and acceptance criteria.

`--target wasi --wasi-preview 1` is a sibling output for hosts that take core
modules; its profile and host contracts are in
[WASI_P1_OUTPUT.md](WASI_P1_OUTPUT.md). Everything on this page describes
`--target wasi`.

The [combined component qualification](audits/wasi-component-validation-2026-10-21/component-integration-20261021.json)
records execution of library and command interfaces, resource ownership and
cleanup, and TCP/UDP/DNS interoperability against matching Linux artifacts.
The [native host platform receipt](validation/wasi-native-host-platforms-20261021.json)
additionally qualifies P1 hosting and the combined native P2 host profile on
Linux x86_64 and macOS ARM64. Windows native hosting remains pending. These
historical results predate the Turnloop replacement and do not qualify the
current provider selection on macOS or Windows. Newer Linux HTTP and partial
0.3.0 qualification is recorded in [WASI_COMPONENTS.md](WASI_COMPONENTS.md); it
does not establish complete P3 support or wider guest-output platform support.

The [combined landing receipt](validation/wasi-component-landing-20261027.json)
records current-main Linux native and generated Wasm execution, positive moving-GC
witnesses, the Windows engine/provider compile check, and the exact lint and
full-runtime failures. It also records which qualified inputs differ from the
final landing source; historical receipts retain their original scope.


WASI components run through a host such as Wasmtime. The current repair was
tested on Linux x86_64 with Wasmtime 48.0.0, wasi-sdk 34,
nightly-2026-10-04 and LLVM 22. Fresh Windows x64 qualification is recorded below. See
[Wasmtime platform support](https://docs.wasmtime.dev/stability-platform-support.html)
and [the agreed scope, #11375](https://github.com/PerryTS/perry/issues/11375).

## Toolchain prerequisites

WASI code generation requires **LLVM >= 22.1.5**. For the default in-process
backend this is the LLVM linked into Perry, so upgrading a system clang does
not upgrade an existing Perry binary: rebuild Perry against the supported
LLVM. If the external clang backend is explicitly selected, that clang must
also satisfy the minimum. Perry checks the selected backend before code
generation and does not automatically switch backends. Native targets retain
their existing requirements.

LLVM [issue #194184](https://github.com/llvm/llvm-project/issues/194184)
miscounted EH pad depth in `fixCallUnwindMismatches` and could abort on complex
WASI exception CFGs, including Storage's glob closure. The fix,
[`5c9647b8e680`](https://github.com/llvm/llvm-project/commit/5c9647b8e680),
shipped in LLVM 22.1.5. The regression witness is compiled through Perry's
in-process LLVM in the WASI codegen CI job.

Build hosts also need WASI SDK 34 and the source-matched wasm32 runtime;
Wasmtime 48.0.0 with exceptions enabled is the tested execution host.

## Release artifacts

The release pipeline builds a separate `perry-cross-wasm32-wasip2.tar.gz`
runtime bundle from the same pinned source revision as its compilers, and
a `perry-cross-wasm32-wasip1.tar.gz` bundle beside it for `--target wasi --wasi-preview 1`.
Each manifest records the Perry version, source commit, target triple, archive
size and SHA256. Neither contains native stdlib or UI archives.

Release packaging enables WASI on every release host: macOS ARM64 and x64,
Linux x86_64 and ARM64 on GNU and musl, and Windows x64 and ARM64. Their
compiler builds enable `perry/target-wasi`, including later extension-library
builds that can relink the compiler, and their release archives place the WASI
runtimes under `wasm32-wasip2/release/` and `wasm32-wasip1/release/` beside the
executable, where the compiler discovers them automatically. On every host
except Windows the compiler also carries lld's wasm linker, so a
`--target wasi --wasi-preview 1` link needs no `wasm-ld` on the machine; Windows links with
the `wasm-ld` of a WASI SDK. Ordinary Cargo builds still require the explicit
`target-wasi` feature.

Before packaging those host archives, the workflow copies the release compiler
outside the source checkout, verifies that a missing runtime is rejected,
installs the source-matched bundle, and runs all smoke, acceptance and
pinned-Node comparison suites. The same check runs for the wasip1 bundle with
`--target wasi --wasi-preview 1`, and also verifies that every module it builds imports only
`wasi_snapshot_preview1`. This checks the archive installation and runtime
discovery path in addition to source-tree compilation. Republishing a tag
that predates this release profile does not retroactively claim WASI support.

WASI SDK 34 remains a host prerequisite for `--target wasi`: install its
archive for your host and set `WASI_SDK_PATH` to its extracted directory.
`--target wasi --wasi-preview 1` needs no wasi-sdk: the Linux x86_64 and macOS ARM64 release
compilers carry lld, and the Windows one needs a `wasm-ld` (wasi-sdk's or
LLVM's lld on `PATH`); its runtime bundle carries wasi-libc
([WASI_P1_OUTPUT.md](WASI_P1_OUTPUT.md)). Node-API addons still need wasi-sdk.
Running the emitted component also requires the WASI interfaces and
exception-handling support stated above.

For a package-manager layout that does not preserve the bundled cross-target
directory, extract the **matching release's** runtime bundle into a dedicated
directory and set `PERRY_RUNTIME_DIR` to it when compiling WASI. Do not point
this variable at the native runtime directory. For example:

```sh
mkdir -p "$HOME/.perry/wasi-runtime"
tar -xzf perry-cross-wasm32-wasip2.tar.gz -C "$HOME/.perry/wasi-runtime"
PERRY_RUNTIME_DIR="$HOME/.perry/wasi-runtime" perry compile app.ts --target wasi -o app.wasm
```

The wasip1 bundle is extracted the same way, into its own directory, and used
with `--target wasi --wasi-preview 1`.

The [staging run](https://github.com/PerryTS/perry/actions/runs/39607165661)
qualified source `9ed1d5a0164fa711cc404571b3fd8355e23a9c89` on Linux x86_64 GNU,
macOS ARM64 and Windows x64. Each isolated installation rejected a missing
runtime, then passed all 36 cases (6 smoke, 20 acceptance and 10 pinned-Node).
The final release archives were downloaded and checked against GitHub's
artifact digests and their archive checksum sidecars. Their compiler and WASI
runtime bytes exactly match the tested installations; every runtime manifest
names the tested source. The [packaging receipt](audits/wasi-component-validation-2026-10-21/wasi-release-artifacts-20261021.json)
records the artifact identities, checksums and per-platform results.

This was a build-only staging run with no tag or publication. Older published
releases may not contain these assets; qualification of staged archives does
not establish their availability in a published release.

## Output size and debugging

Command links strip symbols and DWARF and compress relocations by default.
When both Binaryen's `wasm-opt` and `wasm-tools` are installed, Perry links a
core module, runs `wasm-opt -Oz` with an explicit set of WASI-compatible
features, then creates the WASIp2 component with `wasm-tools component new`.
The compiler embeds the Preview 1 reactor adapter for runtime dependencies
that still use Preview 1 imports, including TCP random initialization.
It checks `$WASI_SDK_PATH/bin` (or `/opt/wasi-sdk/bin`) first, then `PATH`.
The qualified versions are Binaryen 133 and wasm-tools 1.262.0. Release
packaging should ship host-specific copies of both alongside SDK clang, or
place them on `PATH`, to provide the full size reduction out of the box.

If either tool is absent, compilation still produces a stripped component
with compressed relocations; `--verbose` reports the skipped optimization
once. If an installed tool fails, compilation fails with its diagnostics.
Set `PERRY_KEEP_SYMBOLS=1` to preserve names and existing DWARF. This also
skips relocation compression and wasm-opt, which change debug offsets.
`PERRY_DEBUG_SYMBOLS` honors the same preservation path.

## Implemented contracts

- Arguments, environment variables, standard output, and filesystem access
  through explicit directory preopens. Denied filesystem access raises a
  catchable error.
- `for await (const chunk of process.stdin)` without threads: the event loop
  polls fd 0 and an idle loop waits in that poll, as on preview 1. Before
  #13953 the stdin reader was a thread, and its spawn panicked with
  `failed to spawn thread: ... Not supported`. `process.stdin.on("data")`
  uses perry-stdlib's readline, which both WASI archives bundle.
- perry-stdlib and the Node module crates (http/http2, zlib, ws) ride in the
  runtime archive of both WASI targets, as one Rust staticlib under one
  allocator (`perry-runtime-static`'s `wasi-node-modules`): web streams,
  webcrypto, `node:crypto` and the http modules link under `--target wasi` as
  under `--target wasi --wasi-preview 1`. The linker keeps only what the program reaches.
- `navigator.userAgent` is `"Node.js/24"` and `process.version` is `v24.22.1`
  on every target, WASI included. These are compatibility values for code
  that feature-detects Node; no Node.js is embedded or required.
- UTC date operations. Local-time operations use the existing UTC fallback.
- Nested exceptions, catch/finally/rethrow, runtime-originated errors and
  errors crossing promise callbacks. Generated regions use wasm-native
  `invoke`/`catchswitch`/`catchpad` lowering and the standard tag-0 ABI, with a
  Perry exception-class check that forwards foreign exceptions. Each lexical
  boundary owns a depth-only checkpoint restoring the GC shadow stack,
  runtime handles, and managed guards. Runtime callbacks use the same wasm
  catch shape; an outer command boundary reports uncaught throws. Generated
  functions contain no `setjmp`, and linking does not require `libsetjmp`.
- Perry's collector, including moving collections. GC slot descriptors
  distinguish native 32-bit pointers from 64-bit tagged values, including
  object metadata, promises, errors, regexps, buffer owners and lazy JSON.
  Map/Set allocation classifiers account for allocation padding on ILP32.
- Runtime and generated closure ABIs agree on wasm indirect-call signatures,
  including class-method function objects. Tagged values retain all 64 bits
  when reflecting on objects and classifying native handles.
- Timers, cancellation and promise microtasks continue while sockets are
  active. The WASIp2 transport uses nonblocking wasi-libc sockets and a bounded
  event-loop wake deadline; callbacks run after transport borrows are released.
- DNS through wasi-libc's WASIp2 resolver, and TCP listen/accept/connect,
  read/write, write-side shutdown and close. The runtime static archive bundles
  the existing net extension and its callback bridges with one Rust allocator.
  Network denial produces the socket's normal asynchronous error event.
- `node:dgram` UDP sockets over wasi-libc's WASIp2 UDP, polled by the same
  event-loop pump. `reuseAddr` is accepted and does nothing: WASI sockets have
  no `SO_REUSEADDR`, so a second bind of the same address fails as an ordinary
  `EADDRINUSE`. `ipv6Only: true` and multicast source/interface options raise
  `ENOTSUP`.
- Node-API addons linked statically into the component. A package listed in
  `perry.nativeAddons` declares its wasm32 build as
  `{"name": "<pkg>", "wasm": {"<entry .node path>": ["<archive>", ...]}}`
  (archive paths relative to the project `package.json`). Perry pre-links each
  addon's archives into one relocatable object rooted at
  `napi_register_wasm_v1`, makes every other symbol of it local (two addons
  may define the same names), and registers it under the native logical id,
  so `require` of the entry resolves to it as it does to the sidecar addon on
  native targets. Addons are built without C++ exceptions (the noeh libc++
  is linked); `.node` files themselves are never loaded on WASI.
- `parallelMap`/`parallelFilter` run sequentially; `spawn` is deferred on the
  current agent with promise adoption and rejection. Captured references and
  pending results remain rooted. There are no parallel WASIp2 worker threads.
- Child process creation throws a catchable `ERR_NOT_SUPPORTED` error with
  `child_process is not supported on WASI`, including fork and async creation.

The net extension builds its rustls client path with WebPKI roots on WASI;
TLS interoperability is not established by the TCP acceptance probes.
Unix-domain/named pipes, loaded (`.node`) addons, host process creation,
and general platform-specific Node/Bun APIs are outside the tested profile.
This is not a claim of complete Node API compatibility. Fresh compiler/runtime
builds pass on Linux, macOS and Windows, as detailed below. Typed library
components have a separate
[implementation and qualification record](WASI_COMPONENTS.md).

## Acceptance and CI

The 2026-10-21 repair, based on
`20fde48d3fa03d0a77699b7374f55e38cb143b59`, restores fresh compiler and
runtime builds and linked execution on Linux x86_64. Measured with
Wasmtime 48.0.0, wasi-sdk 34, LLVM 22 and nightly-2026-10-04:

- **6/6 smoke**, **20/20 acceptance**, and **10/10 comparisons with Node 26.5.1** pass.
- **9/9 exact-source ABI/closure lowering tests**, **16/16 focused native
  layout, builtin-entry and image-classifier tests**, and **6/6 runner tests**
  pass. The generated ABI table matches the source and the Node pin check passes.
- The native ABI checker passes after teaching it that `[DOUBLE; 6]` means
  six parameters. The former `js_eval_in_scope` arity report was a checker
  false positive; the codegen and runtime signatures already agreed.
- File-size, address-classification and GC-holder inventory gates remain red
  on the baseline. The address and GC-holder diagnostics introduce no new
  issue paths. This is not a clean full-CI result or a full native test sweep.

The runtime build uses all default features except `alloc-mimalloc`, as
selected by `scripts/wasi/wasi_build_runtime.py`, with 16 release codegen units.
The initial 689 compiler diagnostics were traced to pointer-bearing custom
sections, 64-bit layout assumptions and the missing owner-link socket
transport. Repairs use constructor-registered linear-memory image records,
explicit ILP32 descriptor layouts, preserved `BandDir` offsets and pinned
transport owners/completions. The original layout assertions remain effective.

Execution then exposed macro-generated symbols omitted by the ABI checker,
incorrect internal array FFI declarations and the missing runtime feature
installer. The repaired WASI link installs the program's selected runtime
features before user code. The new fixtures exercise static metadata across
moving GC, array prototype calls, URL accessors and repeated socket deadlines
across close/reconnect. These are execution results, not compile-only passes.

On macOS ARM64 on 2026-10-21, the Linux-produced repaired artifacts pass
**6/6 smoke**, **20/20 acceptance**, and **10/10 fresh comparisons with Node
26.5.1**, using native Wasmtime 48.0.0. SHA256 checks verify all 36 Wasm
artifacts and 74 fixture/configuration/expected-output inputs against the
Linux validation snapshot. The [validation receipt](audits/wasi-component-validation-2026-10-21/wasi-macos-20261021.json)
records the cases, tool versions, and hashes. This qualifies execution on that
host, not a macOS build of Perry. Logs and the artifact manifest are in the local audit's
`reports/2026-10-21-wasi-macos` directory.

Fresh Linux and macOS CI builds subsequently passed **6/6 smoke**, **20/20
acceptance**, **10/10 Node comparisons**, and **7,458 IR runtime-call ABI
checks** on 2026-10-21. See the [Linux job](https://github.com/PerryTS/perry/actions/runs/39574495557/job/119136673285)
and [macOS job](https://github.com/PerryTS/perry/actions/runs/39574495557/job/119136673071).
These jobs built both Perry and the WASI runtime from source on their hosts.
The [Windows job](https://github.com/PerryTS/perry/actions/runs/39574495557/job/119136673535)
built the compiler and runtime, but all six smoke links failed with
`wasm-ld: malformed uleb128, extends past end`. [PR #12954](https://github.com/PerryTS/perry/pull/12954)
repaired the LLVM object-buffer length handling. A [fresh Windows x64 run](https://github.com/PerryTS/perry/actions/runs/39583374325/job/119166310790)
on `44d754947860a101f27131b22c2363b5cc3f6e26` then rebuilt both compiler
and runtime and passed **6/6 smoke**, **20/20 acceptance**, and **10/10 Node
comparisons**. Windows IR inspection and component-host qualification are
not covered by that command-profile result.

Verified on Windows x64 on 2026-10-08 with the standard release runtime build:
**18/18 acceptance**, **6/6 smoke**, and **10/10 Node comparisons** pass. Native
GC regressions pass **171 tests** (one existing ignored test); WASI codegen unit
tests pass **10/10**, the component-linker regression passes, and the six Python
harness tests pass. The no-default-features WASI runtime check, runtime ABI
self-test/table check, Node pin consistency and Actions topology check pass.


The acceptance fixtures exercise bytes/DataView, UTC dates, preopened files,
permission denial, arguments/environment, GC edges under forced evacuation,
tagged reflection, exceptions across runtime/callback boundaries, timers,
DNS, loopback TCP, timers plus GC during TCP, socket reuse with deadlines,
static image metadata and builtin accessors, sequential thread fallbacks,
and unsupported child processes. The smoke suite adds classes, closures,
collections, iterators, values and exit status. Ten existing gap programs are
compared against the pinned Node 26.5.1 oracle, including advanced classes,
objects, JSON, regexp and async behavior.

The WASI codegen CI job is configured to run the complete acceptance, smoke and ten-case gap
suites on Windows, Linux and macOS; fresh builds pass on all three platforms.
The full platform matrix retains its
extended-suite routing. A separate Linux `wasi-execution` job runs the complete
command smoke, acceptance and pinned-Node comparison suites for core PRs and
in the sweep/full tiers. It builds the compiler and WASI runtime from the same
revision and feeds the required `pr-gate`; a planned job that is skipped,
missing, cancelled or failed makes that gate fail. Docs-only PRs skip execution.
A parallel `wasi-components` job runs both typed-component harnesses,
including resource lifetimes, moving GC and Rust/Perry composition, and
retains their execution evidence; `wasi-native` runs the `target-wasi` unit
tests, `wasi-component-units` the component-model unit tests, and
`wasi-execution-p1` the preview 1 command suites. The sixth required job,
`wasi-p1-host`, runs the reference host against the same compiler and archive.
The command-profile promotion uses the demonstrated Linux baseline
in run39574495557; component qualification is recorded separately in
[WASI_COMPONENTS.md](WASI_COMPONENTS.md).
The baseline repair landed in [PR #12931](https://github.com/PerryTS/perry/pull/12931);
the initial measurements above came from local/validation hosts, with the
subsequent per-platform CI results linked separately.
Build and per-case logs are retained under `/root/codex-wasi-20261021/logs` and
copied to the local audit's `reports/2026-10-21-wasi-implementation` directory.

## Reproducing on Windows

Configure the repository's pinned Rust and LLVM 22 toolchain first. Python
3.10+ is required. From the repository root in PowerShell:

```powershell
. ./scripts/wasi/wasi_toolchain.ps1
rustup target add wasm32-wasip2
cargo build --locked -p perry --no-default-features --features compile-cli,target-wasi
python scripts/wasi/wasi_build_runtime.py
python scripts/wasi/wasi_run.py target/debug/perry.exe --suite smoke --output .cache/wasi-smoke
python scripts/wasi/wasi_run.py target/debug/perry.exe --suite acceptance --output .cache/wasi-acceptance
python scripts/wasi/wasi_run.py target/debug/perry.exe --suite gap --node <path-to-pinned-node> --output .cache/wasi-gap
```

The checksum-pinned PowerShell installer supports Windows x64 and ARM64;
only x64 was tested. The runtime build uses standard release settings and
all runtime default features except the 64-bit-only allocator (`alloc-mimalloc`).
LLVM development headers
are needed to build the wasm exception-model target-options shim.

On x86_64 or ARM64 Linux/macOS, configure tools with the checksum-pinned shell
installer, then use the same Python commands with the platform compiler path:

```bash
toolchain_env="$(./scripts/wasi/wasi_toolchain.sh .cache/wasi)" && eval "$toolchain_env"
```

The installer selects the upstream host architecture, uses the platform's
SHA256 tool, and quotes installation paths for bash. It also configures
shell-escaped C flags for runtime builds in paths containing spaces. Shell
build/smoke entry points delegate to the portable implementations. Installing
the tools alone does not establish Perry build or execution parity.
The ARM64 macOS installer passed a real download/checksum/extract cycle and
C-to-WASI command execution, including a cached installation path containing
spaces and an apostrophe. Intel macOS and ARM64 Linux asset pins are verified
against upstream release metadata; their installers have not been executed.

Fixtures run in separate working directories. Filesystem probes explicitly
preopen their working directory. Networking probes grant `-S inherit-network=y`;
DNS also grants `-S allow-ip-name-lookup=y`. Denial fixtures grant neither.
Arguments follow the component path. GC fixtures set `PERRY_GC_FORCE_EVACUATE=1`
and `PERRY_GC_VERIFY_EVACUATION=1` in the guest environment.

Harness and ABI checks:

```powershell
python tests/tooling/infrastructure/test_wasi_run.py
python scripts/check/runtime_abi_check.py --self-test
python scripts/check/runtime_abi_check.py --check-wasm-abi
python -X utf8 scripts/ci/check_actions_topology.py
cargo test --locked -p perry --bin perry --no-default-features --features compile-cli,target-wasi links_a_wasip2_component -- --nocapture
```

`--filter` accepts repeatable fixture-name substrings. Compile failures,
timeouts, missing artifacts, oracle failures and output/exit mismatches fail
the run. `--output` preserves `report.json`, compilation logs, stdout and
stderr; without it the files are temporary. The historical `core` suite remains
available for quick diagnostics; CI gates the complete `acceptance` suite.

## Native Preview 1 hosting

Running third-party Preview 1 core modules inside native Perry is a separate
profile. See [WASI_P1_HOSTING.md](WASI_P1_HOSTING.md) for the `node:wasi` host,
capability ownership, execution tests and limitations.

CI preserves per-case logs, reports, Wasm outputs, generated LLVM IR and
compiler objects under the `wasi-validation-<OS>-<SHA>` artifact. Failed
Windows jobs additionally retain the matching WASI runtime archive for
linker diagnosis. Locally, use `scripts/wasi/wasi_run.py --output <directory>
--keep-intermediates` to retain the same evidence without changing the
compiler backend. These test artifacts are not shipping release packages.
