# Building from Source

## Prerequisites

- Rust toolchain: install [rustup](https://rustup.rs/); the workspace pins
  `nightly-2026-11-15` in `rust-toolchain.toml` because its exception transport
  needs nightly unwind-table flags. Running Cargo from the checkout installs
  or selects the pinned toolchain automatically, with its `rust-src` component:
  every build of the workspace compiles the Rust standard library from source
  without its optional backtrace support (`.cargo/config.toml` `[unstable]`:
  `build-std-features = []`, where rustup's prebuilt std has `backtrace`,
  `panic-unwind` and `compiler-builtins-c`), which keeps std's DWARF
  symbolizer (~170 KB of code) out of every program Perry links. It adds about 20 s per target to a cold build. A Rust panic inside
  the runtime still prints its message and location; `RUST_BACKTRACE` has no
  effect. Tests build with `panic=abort` like everything else, so libtest runs
  each test in its own process and `catch_unwind` catches nothing.
  The Cargo configuration sets this panic strategy for both dev and release
  builds, including standalone fixture workspaces: they inherit the std build
  configuration but not the root workspace's manifest profiles.
  This applies to Perry's own archives and to every program without a Rust
  native library. A user's Rust native-library crate (the `perry.nativeLibrary`
  crates Perry builds with plain `cargo`) is built with the user's own toolchain
  and keeps that toolchain's std, symbolizer included; Perry does not impose
  `-Zbuild-std` on it (the user's toolchain may be stable or lack `rust-src`).
  The std-symbolizer gate covers every Perry archive and every program that
  links no user Rust library.
- System C compiler (`cc` on macOS/Linux, MSVC on Windows)
- **libclang** — the `libsqlite3-sys` build script runs `bindgen`. Missing it
  aborts the build with `Unable to find libclang`. Install `libclang-dev`
  (Debian/Ubuntu), `clang-devel` (Fedora) or `clang` (Arch). For a
  non-standard location set `LIBCLANG_PATH` to the directory holding
  `libclang.so`; if bindgen then reports `'stdarg.h' file not found`, also set
  `BINDGEN_EXTRA_CLANG_ARGS="-isystem <clang-resource-dir>/include"`.
- **LLVM 23 development files** (23.1.0 or later) — required by Perry's default
  in-process codegen backend. `llvm-config --version` must report LLVM 23
  (`brew install llvm`, apt.llvm.org `llvm-23-dev`, or the official Windows
  tarball). If `llvm-config` is not on `PATH`, set `LLVM_SYS_231_PREFIX` to the
  LLVM 23 prefix. On Windows this variable is mandatory and must point at the
  extracted LLVM 23 development archive used by the build. LLVM 22 is not
  supported: release/22.x miscompiles integer subtraction reductions in
  unrolled loops (LLVM #210957).
- `make build-dev` provisions its pinned build tools automatically. For
  `make build-prod`, install the pinned Mr Boxington once with `make mbx-deps`.

An external clang is not part of the normal in-process codegen path. Install a
matching clang only when working on a path that explicitly invokes it (for
example Windows host `--embed`) or when building with
`--no-default-features` to bisect the textual-IR backend.

## Build

```bash
git clone https://github.com/PerryTS/perry.git
cd perry

# Build the fully optimized product and its dependency closure
make build-prod
```

The binary is at `target/prod/perry`.

The workspace deliberately defaults to the `perry` CLI. Bindings, platform
adapters, test support, and release-only archives are selected explicitly by
their CI/release jobs. Workspace-wide host commands must use the centralized
platform exclusions described in the [crate policy](crate-policy.md).

## Build taxonomy (dev / prod, with compatibility profiles)

A cargo command without a profile uses `perry-dev` (`[build] profile` in
`.cargo/config.toml`) and shares `target/perry-dev` with `scripts/dev_build.sh`;
`--profile dev`, or `CARGO_BUILD_PROFILE=dev`, gives the plain debug build in
`target/debug`. CI sets that variable. `cargo install` and `cargo bench` keep
their own profiles. The `release` and `dist` names remain for existing CI,
tooling, and reproducible investigations.

| Goal | Command | Profile |
|------|---------|---------|
| Fastest correctness feedback | `cargo check -p perry` | `perry-dev` |
| Plain debug build | `make build-dev` (or `cargo build --profile dev -p perry`) | `dev` |
| Local development | `cargo build -p perry` | `perry-dev` |
| Fully optimized local production build | `make build-prod` | `prod` |
| Release-compatible build | `cargo build --release` | `release` |
| Official distribution artifacts | `cargo build --profile prod ...` | `prod` |

- **`dev`** keeps debug info and prioritizes compilation speed (`opt-level = 0`,
  `codegen-units = 256`, debug assertions on, and no LTO). Direct Cargo builds
  use Cargo incremental compilation; `make build-dev` lets mbx manage learned
  incremental state while preserving shared-cache reuse for matching outputs.
  It keeps `panic = "abort"` so locally built Perry runtime archives preserve
  the production exception transport contract. `make build-dev`
  routes through Mr Boxington. Output is at `target/debug/perry`.
- **`perry-dev`** inherits `release` but disables the expensive distribution
  settings (`lto = false`, `codegen-units = 16`, `opt-level = 1`,
  `incremental = true`, no strip) so the edit/build loop stays short. Output is
  at `target/perry-dev/perry`.
- **`prod`** inherits the optimized distribution settings (ThinLTO,
  `opt-level = 3`, strip) and uses 16 codegen units to parallelize compilation.
  ThinLTO still optimizes across those units. Release workflows and
  `make build-prod` use Mr Boxington and write to `target/prod/`.
- **`dist`** is retained as a compatibility profile with the same optimized
  settings. New build commands should use `prod`.

After a `--timings` build, `scripts/build/cargo_timing_summary.py` prints the slowest
units so build-time regressions are visible.

### The local edit-build-test round

`scripts/dev_build.sh` is the one command for local iteration on macOS and
Linux. It always passes the same packages, features and environment, so no
command throws away what another one built:

```bash
scripts/dev_build.sh clone ../built-worktree   # first, in a new worktree
scripts/dev_build.sh                           # perry, the archives, their sidecars
scripts/dev_build.sh test perry-ext-http       # one crate's unit tests
scripts/dev_build.sh instr                     # the instrumented archives
scripts/dev_build.sh clean                     # delete what the current build does not use
```

- `libperry_stdlib.a` bundles `perry-ext-http`, `-net`, `-ws`, `-zlib` and
  `-bcrypt`. Adding `-p perry-ext-http` or the `external-http-*-pump` features
  to the build changes nothing.
- A program that imports `better-sqlite3`, `argon2`, `sharp` or another package
  with an archive of its own needs that archive from one Cargo graph with the
  stdlib. Built alone, it holds a second copy of `perry-ffi`, and programs fail
  with `Invalid native property owner`. The script leaves it out because it
  changes the features of the stdlib. Build it once and run the script again;
  from then on the script keeps it up to date:

  ```bash
  cargo build -p perry -p perry-runtime-static \
    -p perry-stdlib-static -p perry-ext-better-sqlite3
  ```

- `--no-incremental` before the command (`scripts/dev_build.sh --no-incremental`)
  builds without the incremental cache, which takes about 30 GB per worktree.
  Use it in a worktree that builds a tree once, such as a pull request to check.
  Building an unchanged tree again still compiles nothing, but a one-line edit
  in `perry-runtime` compiles 18 workspace crates in full, the compiler
  included: the realm generators read the sources of every crate linked with
  the runtime. Keep the default where you edit.
- Cargo keys its artifacts on that choice, so the worktree remembers it for
  every command of the script, and a built worktree refuses the other one. To
  change it, run `scripts/dev_build.sh --no-incremental clean`, or
  `--incremental clean` for the way back. The script ignores
  `CARGO_INCREMENTAL`; a plain `cargo` command in a worktree without the cache
  needs `CARGO_INCREMENTAL=0`.
- `clean` builds, then deletes what that build does not use: old variants under
  `target/perry-dev/build` (the next `test` compiles its own again),
  `target-instr`, and the incremental cache of a worktree that opted out. The
  `_instr` archives stay. It deletes nothing while a process has files open in
  `target` or `target-instr`.
- A build that changes the runtime or stdlib archive deletes the `_instr`
  archives, which no longer match it; run `instr` again when you need them.
- `scripts/build/rustc_cutoff.py`, which the script sets as `RUSTC_WRAPPER`, skips a
  workspace crate when everything `rustc` read last time has the same content,
  and compiles the others with the parallel frontend (`-Zthreads=8`).
- `clone` starts `target/perry-dev` from an APFS clone of a built worktree,
  which copies no data. Both worktrees must read the same Cargo configuration:
  one nested in another checkout also loads that checkout's
  `.cargo/config.toml`, and shares nothing with one that is not. The new
  worktree makes the same choice about the incremental cache. With the other one
  (`scripts/dev_build.sh --no-incremental clone <worktree>`) its first build
  reuses only the third-party crates, and the cache is not copied.

### Faster development rebuilds with Blaze

`make build-dev` installs verified [Blaze](https://github.com/indexable-inc/blaze)
and mbx 1.28.0 binaries, selects their matching `nightly-2026-10-25` compiler,
and activates the Cargo shim automatically. Linux GNU x64/ARM64 and Apple
Silicon macOS use the prebuilt toolchain pinned in `scripts/build/blaze.ref`.
Setup fails if the download or compiler identity cannot be verified.

The default upstream archive currently targets an older compiler. These
prebuilts come from the pinned upstream source, built once in the shared
[jdalton/blaze release workflow](https://github.com/jdalton/blaze/actions/workflows/release.yaml).
Project builds download them without compiling Blaze. The development Docker
image installs them under `/opt/mbx-blaze`, outside the checkout mount.

Development builds retain `force-unwind-tables=yes` for exception transport.
They use full unwind tables because Blaze refuses `use-sync-unwind=yes`.
Host production commands retain the repository's compiler and compact-table
configuration unless custom Rust flags override it. The development image
uses full tables by default; use the production Dockerfile for distribution builds. `PERRY_DEV_RUSTFLAGS` customizes development flags and must preserve
`-C force-unwind-tables=yes`.

The first build loads the workspace. Later supported edits use Blaze while
mbx caches dependencies and manages worktree targets. Explicit `--release`
and `--profile` builds stay on Cargo and mbx. The Rust unit-test CI job uses
the same prebuilts and mbx object cache. Other production checks retain the
normal compiler path. The tools remain experimental. In a Linux ARM64 development image,
`perry-native-registration` passed 27 tests through Blaze. The `no_std`
`perry-abi` crate passed four tests only after Blaze reported missing
`lang_start` and fell back to Cargo. Full workspace compatibility is not
established. Linux ARM64 and Apple Silicon passed a separate edited-program
probe that also verifies an mbx dependency cache hit.

### Compiler cache for ephemeral worktrees

Short-lived worktrees and coding agents can opt into a compiler cache shared
outside the repository. Install `sccache` in your user environment, then run
Cargo through the wrapper:

```bash
./scripts/build/cargo_cached.sh check -p perry

# Slim, optimized developer CLI
./scripts/build/cargo_cached.sh build -p perry \
  --no-default-features --features dev-cli
```

The wrapper disables Cargo incremental compilation because `sccache` cannot
cache incremental artifacts. It stores compiler objects under
`${XDG_CACHE_HOME:-$HOME/.cache}/perry/sccache` by default, not in the worktree;
set `SCCACHE_DIR` or `SCCACHE_CACHE_SIZE` to override its `12G` cache policy.
It does not install or configure `sccache` globally.

In a long-lived worktree, use ordinary `cargo` commands instead so the local
incremental cache remains available. Cache benefit depends on the compiler,
flags, dependencies, and how much prior work the cache can reuse.

## Build Specific Crates

```bash
# Runtime only (must rebuild stdlib too!)
cargo build --profile prod -p perry-runtime -p perry-stdlib

# The .a static archives are emitted by separate wrapper crates (#5422), so a
# plain `cargo build` no longer produces them as a side effect. Build them
# explicitly when you need libperry_runtime.a / libperry_stdlib.a (e.g. to link
# compiled programs without the auto-optimize rebuild):
cargo build --profile prod -p perry-runtime-static -p perry-stdlib-static

# `perry` refuses to link workspace archives that lack a GC-effects sidecar
# ("the runtime GC effects sidecar cannot speak for the archives this program
# links"). Write the sidecars after the last cargo call that touches them:
scripts/gc_call_effects/sidecars.sh target/prod

# Codegen only
cargo build --profile prod -p perry-codegen
```

> **Important**: When rebuilding `perry-runtime`, you must also rebuild `perry-stdlib` because `libperry_stdlib.a` embeds perry-runtime as a static dependency.

## Slim developer CLI

The default build is the full official CLI. For compiler work you can build a
slimmer CLI that omits the publish / mobile / updater / native / audit commands
and the non-native codegen backends (#5422):

```bash
cargo build -p perry --no-default-features --features dev-cli
```

`dev-cli` keeps `compile` / `run` / `check` / `types` / `cache` / `dev`. Disabled
commands drop out of `--help`, and disabled `--target` backends report a clear
"built without the `<feature>` feature" error. See `crates/perry/Cargo.toml` for
the full feature list (`full-cli`, `publish-cli`, `backend-wasm`, …).

## Work on the WASI target

`--target wasi` needs a toolchain of its own, which a script downloads and exports:

```bash
toolchain_env="$(./scripts/wasi/wasi_toolchain.sh .cache/wasi)" && eval "$toolchain_env"   # Linux, macOS
. ./scripts/wasi/wasi_toolchain.ps1                                                       # Windows PowerShell
```

Then build the compiler and the runtime for WebAssembly, and run a suite:

```bash
rustup target add wasm32-wasip2
cargo build --locked -p perry --no-default-features --features compile-cli,target-wasi
python3 scripts/wasi/wasi_build_runtime.py
python3 scripts/wasi/wasi_run.py target/perry-dev/perry --suite smoke --output .cache/wasi-run
```

The suites are `smoke`, `core`, `acceptance` and `gap`; `gap` compares with Node and
takes the pinned one in `--node`. `--flavour p1` tests the WASI 0.1 output, `--filter`
selects cases by name and `--keep-intermediates` keeps the object files.

On Linux and macOS, `perry` can carry LLVM's WebAssembly linker, so that users need no
external one. The build adds it when it finds static lld in `PERRY_LLD_DIR` or beside
LLVM. Windows builds always need an external `wasm-ld`.

## Run Tests

```bash
# Product unit targets
cargo test -p perry --bins

# Inspect the nightly CI test scope (all Linux-compatible test crates)
python3 scripts/ci/ci_test_scope.py --full </dev/null

# Specific crate
cargo test -p perry-hir
cargo test -p perry-codegen
```

## Compile and Run TypeScript

```bash
# Compile a TypeScript file
cargo run --release -- hello.ts -o hello
./hello

# Debug: print HIR
cargo run --release -- hello.ts --print-hir
```

## Development Workflow

1. Make changes to the relevant crate
2. `cargo check -p perry` for fast product feedback
3. Run tests for the crates affected by the change
4. Test with a real TypeScript file: `cargo run --release -- test.ts -o test && ./test`

## Project Structure

```
perry/
├── crates/
│   ├── perry/              # CLI driver
│   ├── perry-parser/       # SWC TypeScript parser
│   ├── perry-hir/          # HIR types, data structures, and lowering
│   ├── perry-transform/    # IR passes
│   ├── perry-codegen/      # LLVM native codegen
│   ├── perry-codegen-wasm/ # WebAssembly codegen (--target web-legacy)
│   ├── perry-codegen-js/   # JS minifier of the web output
│   ├── perry-codegen-swiftui/ # Widget codegen
│   ├── perry-runtime/      # Runtime library
│   ├── perry-stdlib/       # npm package implementations
│   ├── perry-ui/           # Shared UI types
│   ├── perry-ui-macos/     # macOS AppKit UI
│   ├── perry-ui-ios/       # iOS UIKit UI
│   └── perry-ext-*/        # Selectively linked native bindings
├── docs/                   # This documentation (mdBook)
├── AGENTS.md               # Agent and contributor traps
└── CHANGELOG.md            # Version history
```

## Next Steps

- [Architecture](architecture.md) — Crate map and pipeline overview
- See `AGENTS.md` for implementation pitfalls

## Development debug information

`dev` (including tests) and `perry-dev` use `line-tables-only` debug information
to retain file/line backtraces while reducing build storage and linking work.
Variable inspection in a debugger requires an explicit local override, such as
`CARGO_PROFILE_DEV_DEBUG=2 make build-dev`. Production stripping is unchanged.

The policy is checked by `python3 scripts/check/check_dev_debug.py` in PR lint.

## Cached Linux linking

The development Make target provisions its cache automatically. Production
builds use `make mbx-deps` first. Linux GNU
x86_64 and AArch64 targets use mold 2.42.0 via `.mbx.toml`; install `clang`
on the build host. MBX downloads the pinned mold release and verifies its
GitHub SHA-256 digest. macOS, Windows, Android and custom musl linker paths
keep the system linker. The core-runtime and Linux release scripts require
MBX instead of silently bypassing the cache when it is missing.

Use `MBX_LINKER=system` explicitly for linker bisection. Do not replace
`RUSTFLAGS`: Perry requires the unwind-table and x86_64 frame-pointer flags
in `.cargo/config.toml`. `share_workspace_root` stays false so panic locations
and debug paths remain real paths; shared outputs may retain their source
checkout paths. Keep package and feature sets consistent across comparisons.

See [MBX managed linkers](https://mr-boxington.jdx.dev/linkers) and
[mold](https://github.com/rui314/mold).

For dedicated Linux agent hosts, use [compressed ZFS build storage](build-storage.md)
and `make build-agent` to check storage before building.
