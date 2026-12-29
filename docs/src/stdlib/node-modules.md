# Node.js modules

This page says which modules of Node.js a Perry program can use. It is for people who bring
an existing program.

**Every built-in module can be imported**, with or without `node:`. Perry has its own version
of each, so behavior can differ in details even where the table names no limit. The
[API reference](../api/reference.md) lists every function; it is made from the compiler's own
list, and marks with ⚠ what exists but does little.

```bash
perry check src/                               # names what your program uses and Perry lacks
perry compile src/main.ts --strict-unimplemented   # refuse to build then
```

Without the flag, a call that Perry does not have throws an error when the program reaches it.

## Modules with limits

| Module | What does not work |
|---|---|
| `inspector`, `inspector/promises` | There is no debugger to connect to. `open()` listens nowhere, `url()` is `undefined`, and `Session.post` answers only `Runtime.enable` and simple `Runtime.evaluate` calls. |
| `repl` | `start()` reads no input. |
| `v8` | Statistics have the fields of Node.js with Perry's numbers, or zeros. |
| `http`, `https` | `Agent.keepSocketAlive` and `Agent.reuseSocket` do nothing. Perry keeps connections open by itself. |
| `zlib` | Streams ignore `strategy`, `memLevel` and the quality of Brotli and Zstandard. |
| `vm` | Runs text in an interpreter, which is slower than compiled code. |
| `worker_threads` | The file of a worker must be known when you compile. See [Dynamic code](../language/limitations.md#dynamic-code-and-module-loading). |
| `module` | `require` and `import()` find only modules that were compiled into the program. |
| `domain`, `readline`, `test`, `dgram`, `dns` | Rare cases differ from Node.js. Test what you use. |

## Modules without a listed limit

`assert`, `async_hooks`, `buffer`, `child_process`, `cluster`, `console`, `constants`,
`crypto`, `diagnostics_channel`, `events`, `ffi`, `fs`, `http2`, `net`, `os`, `path`,
`perf_hooks`, `process`, `punycode`, `querystring`, `sea`, `sqlite`, `stream`,
`string_decoder`, `sys`, `timers`, `tls`, `trace_events`, `tty`, `url`, `util`, `wasi`, with
their parts such as `fs/promises` and `stream/web`.

## Globals

`fetch`, `URL`, `WebSocket`, `Blob`, `AbortController`, the web streams, `structuredClone`,
`crypto.subtle`, `Buffer`, `process`, `performance` and the timers are there without an import.
`WebAssembly` needs the [WebAssembly library](../language/limitations.md#webassembly).

## How Perry is compared with Node.js

Perry runs the same programs as Node.js and compares the output. Which cases differ today
stands in
[`tests/parity/snapshots`](https://github.com/PerryTS/perry/tree/main/tests/parity/snapshots),
one file for each module. [Node compatibility matrix](../testing/node-compat-matrix.md)
describes the comparison of the exports.

For the APIs of Bun, see [Bun programs](../cli/bun-platform.md).
