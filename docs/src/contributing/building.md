# Building from source

How to build Perry, run its tests and try a change. [Faster builds](build-tools.md) has the caches
and special tools; you do not need them to start.

## What you need

- **Rust**, through [rustup](https://rustup.rs/). Cargo installs the pinned nightly by itself;
  `rust-toolchain.toml` says why a stable one does not work.
- **LLVM 23**, the development files, 23.1 or later: `brew install llvm`, `llvm-23-dev` from
  apt.llvm.org, or the official Windows archive. If `llvm-config --version` does not print 23, set
  `LLVM_SYS_231_PREFIX` to the directory of LLVM 23. On Windows always set it. LLVM 22 is refused,
  because it compiles some loops wrongly.
- **A C compiler and linker**: Xcode command line tools, `build-essential`, or the C++ build tools
  of Visual Studio.
- **libclang**, for the build of SQLite: `libclang-dev` (Debian, Ubuntu), `clang-devel` (Fedora),
  `clang` (Arch). If the build says `Unable to find libclang`, set `LIBCLANG_PATH` to its directory.
  If it then misses `stdarg.h`, set
  `BINDGEN_EXTRA_CLANG_ARGS="-isystem <clang resource dir>/include"`.
- **Node.js**, the version in `.node-version`, to compare programs with Node.

To work on one platform you also need:

| Part | Needs |
|---|---|
| iOS, tvOS, watchOS, visionOS | Xcode with their SDKs |
| Android | The NDK (`ANDROID_NDK_HOME`) and `rustup target add aarch64-linux-android` |
| Linux widgets | `libgtk-4-dev libadwaita-1-dev libpulse-dev pkg-config` |
| WASI and the web | [A toolchain of its own](#the-wasi-and-web-targets) |

## Build and try it

```bash
git clone https://github.com/PerryTS/perry.git
cd perry
cargo build -p perry -p perry-runtime-static -p perry-stdlib-static
scripts/gc_call_effects/sidecars.sh target/perry-dev
target/perry-dev/perry compile hello.ts -o hello && ./hello
```

The second package list matters. `perry compile` links `libperry_runtime.a` and `libperry_stdlib.a`,
and only the two `*-static` crates write them. The sidecars tell the compiler which runtime
functions can start the garbage collector; Perry refuses to link archives without them. Write them
again after each build that changes an archive.

`scripts/dev_build.sh` does all of this, skips what did not change and deletes what old builds left.
On Windows, start it in Git Bash. Use it for the [daily round](build-tools.md#the-daily-round).

> A program links the archives, not your source. When a change to the runtime seems to have no effect, look at the
> time of the `.a` files, and set `PERRY_RUNTIME_DIR` to the directory you built.

## Profiles

A Cargo command without a profile uses `perry-dev`.

| Profile | For | Output |
|---|---|---|
| `perry-dev` | Daily work: light optimization, incremental | `target/perry-dev` |
| `dev` | A plain debug build with debug assertions | `target/debug` |
| `release` | What CI tests; measure speed with this or `prod` | `target/release` |
| `prod` | What users get: `make build-prod` | `target/prod` |

`dist` is an old name for the same settings as `prod`. `cargo check -p perry` is the fastest answer
to "does it compile". Backtraces have file and line; to inspect variables in a debugger, add
`CARGO_PROFILE_DEV_DEBUG=2`.

Two things surprise people:

- Every build compiles the Rust standard library too, and a panic aborts. So `RUST_BACKTRACE` has no
  effect, `catch_unwind` catches nothing, and each test runs in a process of its own.
- Setting `RUSTFLAGS` replaces the flags in `.cargo/config.toml`, and without
  `-C force-unwind-tables=yes` exceptions do not work. Repeat the flags of that file, which explains
  each one.

A smaller command line, without publishing, updates and the other targets, builds faster:

```bash
cargo build -p perry --no-default-features --features dev-cli
```

A command that was left out is not in `--help`, and a missing target says
`built without the <feature> feature`.

## Test a change

```bash
./scripts/test_affected_crates.sh --base origin/main                    # Rust tests of what you changed
export PERRY_BIN=target/perry-dev/perry                                 # otherwise target/release/perry
python3 scripts/parity.py run language/array --mode fast                # programs compared with Node
BASE_SHA=origin/main ./scripts/run_lint_gates.sh                        # everything the lint job checks
```

- Stage new files first: the first command does not see untracked ones.
- Do not use `cargo test --workspace` instead. The crates must be built with their own features, and
  some build only on their platform.
- `parity.py` never builds. Build before you run it.

[Test structure](../testing/test-structure.md) says where a new test goes, and
[scripts/README.md](https://github.com/PerryTS/perry/blob/main/scripts/README.md) lists the other
suites.

## The WASI and web targets

`--target wasi` and `--target web` need a compiler built with `target-wasi`, a runtime for
WebAssembly and a linker for it. A script downloads the tools and sets the variables:

```bash
toolchain_env="$(./scripts/wasi/wasi_toolchain.sh .cache/wasi)" && eval "$toolchain_env"   # Linux, macOS
. ./scripts/wasi/wasi_toolchain.ps1                                                       # Windows PowerShell
```

Then build and run a suite:

```bash
rustup target add wasm32-wasip2
cargo build --locked -p perry --no-default-features --features compile-cli,target-wasi
python3 scripts/wasi/wasi_build_runtime.py
python3 scripts/wasi/wasi_run.py target/perry-dev/perry --suite smoke --output .cache/wasi-run
```

The suites are `smoke`, `core`, `acceptance` and `gap`; `gap` compares with Node and takes it in
`--node`. `--flavour p1` tests the WASI 0.1 output, `--filter` selects cases by name, and
`--keep-intermediates` keeps the object files. [Testing the web target](../testing/web-runtime.md)
has the browser tests.

On Linux and macOS the build puts LLVM's WebAssembly linker into `perry` when it finds static lld in
`PERRY_LLD_DIR` or beside LLVM. On Windows `wasm-ld` is always an external program.
