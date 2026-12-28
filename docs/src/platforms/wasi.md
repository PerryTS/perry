# WASI

`--target wasi` compiles a program to a WebAssembly file that runs outside the
browser, in a host such as Wasmtime. Use it to run Perry programs on a server or
inside another application. For the browser, see [WebAssembly / Web](wasm.md).

```sh
perry compile app.ts --target wasi -o app.wasm
wasmtime run -W exceptions=y app.wasm
```

The host must support WebAssembly exception handling. Recent versions of Wasmtime
turn it on by default; older ones need `-W exceptions=y`.

A WASI program starts with no rights. Grant each one on the command line of the
host:

```sh
wasmtime run --dir ./data::/data app.wasm              # files below ./data
wasmtime run -S inherit-network=y app.wasm             # sockets
wasmtime run -S inherit-network=y -S allow-ip-name-lookup=y app.wasm   # and DNS
```

Without the right, a file operation throws an error the program can catch, and a
socket reports its usual asynchronous error.

## Which WASI version

| Version | `--target` | Same thing | Output |
| --- | --- | --- | --- |
| 0.2 (Preview 2) | `wasi` | `wasi --wasi-preview 2`, `wasip2`, `wasm32-wasip2` | A command component |
| 0.1 (Preview 1) | `wasi --wasi-preview 1` | `wasm32-wasip1`; `wasip1` works with a warning | A core module |
| 0.3 (Preview 3) | not supported | `wasip3` and `wasm32-wasip3` are refused | |

Use 0.2 unless your host only takes core modules. A 0.1 module imports nothing but
`wasi_snapshot_preview1`; what it needs from the host, and the optional extensions
for outbound sockets, are in [the preview 1 host contract](wasi-preview1-host.md).

## What you need to compile

| | `wasi` | `wasi --wasi-preview 1` |
| --- | --- | --- |
| WASI SDK 34, in `/opt/wasi-sdk` or `WASI_SDK_PATH` | required | not needed |
| `wasm-ld` | part of the SDK | built into released compilers, except on Windows: there from the SDK or from LLVM |
| Perry's runtime for WASI | in the release archive | in the release archive |

Code generation needs LLVM 22.1.5 or later. That is the LLVM inside `perry`, so a
newer clang on the machine does not help an old `perry`.

If your package keeps the runtime somewhere else, download the bundle of the
**same** release (`perry-cross-wasm32-wasip2.tar.gz` or
`perry-cross-wasm32-wasip1.tar.gz`), extract it to its own directory, and name
that directory for the WASI build only:

```sh
mkdir -p "$HOME/.perry/wasi-runtime"
tar -xzf perry-cross-wasm32-wasip2.tar.gz -C "$HOME/.perry/wasi-runtime"
PERRY_RUNTIME_DIR="$HOME/.perry/wasi-runtime" perry compile app.ts --target wasi -o app.wasm
```

A `perry` built from source needs the Cargo feature `target-wasi`; see
[Work on the WASI target](../contributing/building.md#work-on-the-wasi-target).

## What works

- Arguments, environment, standard streams, files below a granted directory,
  timers, promises, exceptions and the collector.
- `node:crypto`, web streams, WebCrypto, `zlib`, and the `http` modules.
- On 0.2: TCP, UDP (`node:dgram`) and DNS.
- On 0.1: inbound TCP, if the host implements the socket calls.
- Node-API addons linked into the program (see below).

## What does not

- **Threads.** `parallelMap` and `parallelFilter` run one element after the other,
  and `spawn` runs later on the same thread.
- **Child processes.** Creating one throws `ERR_NOT_SUPPORTED`.
- **Local time.** It is UTC.
- **`.node` files.** They are never loaded.
- **Unix sockets and named pipes.**
- **UDP details.** `reuseAddr` has no effect; `ipv6Only: true` and the multicast
  source and interface options throw `ENOTSUP`.

## Node-API addons

A package listed in `perry.nativeAddons` names the archives of its wasm32 build.
Paths are relative to the project's `package.json`:

```json
{
  "perry": {
    "nativeAddons": [
      { "name": "my-addon", "wasm": { "build/Release/my.node": ["wasm/libmy.a"] } }
    ]
  }
}
```

`require("my-addon/build/Release/my.node")` then returns the linked addon. Build it
without C++ exceptions.

## Size

Perry removes symbols and debug information. If `wasm-opt` (Binaryen) and
`wasm-tools` are in the SDK's `bin` or on `PATH`, a 0.2 build also runs
`wasm-opt -Oz`; without them it prints a note under `--verbose` and goes on.
`PERRY_KEEP_SYMBOLS=1` keeps the names and skips that step.

## See also

- [Running WASI modules with `node:wasi`](../stdlib/wasi.md): the other direction, a
  native program that runs a `.wasm` file.
- [WebAssembly components](../native-libraries/components.md): typed libraries that
  cross languages.
