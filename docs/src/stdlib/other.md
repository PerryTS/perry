# Other Modules

Additional npm packages and runtime APIs supported by Perry. These APIs compile
to native code.

## sharp (Image Processing)

Native bindings via `perry-ext-sharp` (v0.5.551). Resizes, format conversion,
and buffer/file output all work.

```typescript,no-test
import sharp from "sharp";

const buf = await sharp("input.jpg")
  .resize(1600, 900)
  .jpeg({ quality: 80 })
  .toBuffer();

await sharp("input.png")
  .resize(300, 200)
  .toFile("output.png");

const placeholder = await sharp({
  create: {
    width: 300,
    height: 200,
    channels: 4,
    background: { r: 30, g: 41, b: 59, alpha: 1 },
  },
})
  .png()
  .toBuffer();
```

## cheerio (HTML Parsing)

`cheerio` has no native binding: `import * as cheerio from "cheerio"` compiles
the real npm package (and its parse5 / htmlparser2 / css-select dependencies)
from source, so selectors, traversal and manipulation behave as on Node.

```typescript,no-test
import * as cheerio from "cheerio";

const html = "<html><body><h1>Hello</h1><p>World</p></body></html>";
const $ = cheerio.load(html);
console.log($("h1").text()); // "Hello"
```

## nodemailer (Email)

`nodemailer` has no native binding: `import nodemailer from "nodemailer"`
compiles the real npm package from source (install it with `npm install
nodemailer`), and its SMTP transport runs over Perry's `net` / `tls`.

```typescript,no-test
import nodemailer from "nodemailer";

const transporter = nodemailer.createTransport({
  host: "smtp.example.com",
  port: 587,
  auth: { user: "user", pass: "pass" },
});

await transporter.sendMail({
  from: "sender@example.com",
  to: "recipient@example.com",
  subject: "Hello from Perry",
  text: "This email was sent from a compiled TypeScript binary!",
});
```

## node:buffer

The third argument to `Buffer.indexOf`, `Buffer.lastIndexOf` and
`Buffer.includes` can set an exclusive end position. Omitting it or passing
`undefined` searches to the end of the buffer. A non-finite numeric end
(`NaN`, `Infinity` or `-Infinity`) sets the end position to zero. A string
in that position selects the encoding.

For a `Blob` or `File` imported from `node:buffer`, await `value.text()` to
read its contents as UTF-8 or `value.arrayBuffer()` to read the bytes.

## zlib (Compression)

Native bindings via `perry-ext-zlib` (v0.5.541).

```typescript,no-test
import zlib from "zlib";

const compressed = zlib.gzipSync("Hello, World!");
const decompressed = zlib.gunzipSync(compressed);
console.log(decompressed.toString()); // "Hello, World!"
```

## ethers (Ethereum)

`ethers` compiles from its npm source (no native binding); see
[Cryptography](crypto.md#ethers) for what works today.

```typescript,no-test
import { ethers } from "ethers";

const wallet = ethers.Wallet.createRandom();
console.log("address:", wallet.address);
console.log("private key:", wallet.privateKey);
```

## events (EventEmitter)

Native bindings via `perry-ext-events` (v0.5.546). The `EventEmitter` shape
matches Node.js — `on`, `off`, `once`, `emit`, `removeAllListeners`.

```typescript,no-test
import { EventEmitter } from "events";

const ee = new EventEmitter();
ee.on("data", (chunk) => console.log("got:", chunk));
ee.emit("data", "hello");
```

The module helper `on(emitter, name)` from `node:events` returns an async
iterator of argument arrays. On an EventEmitter, an `error` event ends
iteration and rejects the oldest pending `next()` with the emitted error.
If no call is waiting, the iterator yields queued events before rejecting
once. Subsequent calls finish with `done: true`. Iterating `"error"` itself
yields those events as data. A web EventTarget gets no extra error listener.

## worker_threads

`markAsUncloneable(obj)` returns `undefined`. Marking an ordinary object makes
`structuredClone` and `postMessage` throw `DataCloneError` when they encounter
it, even inside another object. Passing a proxy to `markAsUncloneable` throws
`TypeError` without invoking its traps.

Omitted or falsy Worker `name` options use `WorkerThread` for both the parent
Worker object and the worker namespace `threadName`. Explicit non-empty string
names remain unchanged.

BroadcastChannel uses the shared EventTarget listener and handler machinery,
including borrowed listener methods, capture matching, `once`, AbortSignal and
listener objects and callable proxies. Closing releases the provider transport
without clearing listeners on an accessible object. See [BroadcastChannel listeners](../threading/overview.md#broadcastchannel-eventtarget-listeners).

Perry compiles statically resolvable worker entry files as separate native
module entry functions. Both the Node `worker_threads` API and the Web/Bun
global `Worker` shape use the same in-process worker runtime; worker source is
never passed to a runtime JavaScript engine. For closure-oriented data-parallel
work, `parallelMap` / `parallelFilter` / `spawn` from `perry/thread` remain the
simpler interface (see [Threading](../threading/overview.md)).

```text
import { Worker, parentPort, workerData } from "worker_threads";

if (parentPort) {
  // Worker thread
  const data = workerData;
  parentPort.postMessage({ result: data.value * 2 });
} else {
  // Main thread
  const worker = new Worker("./worker.ts", {
    workerData: { value: 21 },
  });
  worker.on("message", (msg) => {
    console.log(msg.result); // 42
  });
}
```

`Worker` environment options follow the creating agent's effective environment:

- Omitted, `undefined`, or `null` `env` copies it during construction, after
  option getters have finished. Later changes do not affect that copy.
- An object (including an array) supplies a private environment. Its enumerable
  own string keys and string-coerced values are normalized before `name` and
  before transfer-list detachment. Symbol values throw a `TypeError`.
- `env: SHARE_ENV` shares the creating agent's backing, including a private
  worker environment. Shared descendants retain it after the creator exits.

Private workers never replace the process-wide OS environment. The main agent
and workers sharing its environment retain OS-backed behavior. Aliases of
`process.env` use the same backing for reads, writes, deletion and reflection. Child
processes inherit that effective environment and executable search `PATH` by
default. An explicit child `env` still replaces it; `fork()` adds its IPC and
bootstrap fields after selecting the base environment.

A property descriptor reads the requested key from the live backing. Enumeration
refreshes the mirrored fields in native backing order and retains strings whose
values are unchanged. Shared additions, deletion and reinsertion are reflected by
own-key enumeration, JSON serialization and object spread.

Web Worker module URLs are discovered relative to the importing source file:

```typescript,no-test
// main.ts
const worker = new Worker(new URL("./worker.ts", import.meta.url), {
  type: "module",
});
worker.onmessage = (event) => console.log(event.data);
worker.postMessage({ value: 21 });

// worker.ts
onmessage = (event) => {
  postMessage({ result: event.data.value * 2 });
  close();
};
```


## Bun runtime plugin registration

`import { plugin } from "bun"` and `Bun.plugin` accept a plugin object with
`name` and `setup`, or a setup function. Perry calls setup synchronously with
a builder containing inert `onLoad`, `onResolve`, `onStart`, `onEnd`, and
`module` methods and an empty, mutable `config` object. Registered hooks are
ignored. Synchronous setup returns `undefined`; asynchronous setup returns a
promise that settles when setup completes. Setup errors propagate to the caller.
`plugin.clearAll()` and `Bun.plugin.clearAll()` return `undefined`.

This lets libraries such as OpenTUI finish their runtime plugin installation
bookkeeping. It does not add runtime source transforms or load user JavaScript
plugins into a native binary. An unresolved dynamic import of a `.tsx` or `.jsx`
file reports that its file type needs a runtime transform the native build does
not include. Statically compiled imports use the normal compiler pipeline.
The registrar is marked as partial support in the API manifest and follows
`PERRY_STUB_DIAG` and `PERRY_STRICT_STUBS`.

As with other Bun shims, only member access is lowered: bare `typeof Bun`
remains `"undefined"`, and a local binding named `Bun` takes precedence.

## bun:jsc

`heapStats()` and `heapStats(true)` return memory diagnostics for the calling
thread. Static imports, dynamic imports, and `require("bun:jsc")` expose the same
function. The optional argument is accepted for Bun compatibility and ignored.

```typescript,no-test
import { heapStats } from "bun:jsc";
const stats = heapStats();
console.log(stats.heapSize, stats.objectCount, stats.objectTypeCounts);
```

The [Bun HeapStats API](https://bun.com/reference/bun/jsc/HeapStats) uses
JavaScriptCore measurements. Perry supplies its own heap and allocator counters:

| Field | Perry meaning |
| --- | --- |
| `heapSize` | Allocated arena bytes plus tracked malloc GC blocks, including headers. |
| `heapCapacity` | Reserved arena bytes plus tracked malloc GC blocks; at least `heapSize`. |
| `extraMemorySize` | Zero; external backing storage is not separately measured. |
| `objectCount` | Allocated GC cells found by the heap walk. |
| `objectTypeCounts` | Cell counts keyed by Perry's GC type names. |
| `protectedObjectCount` | Pinned GC cells, approximating native protection. |
| `protectedObjectTypeCounts` | Pinned cell counts by Perry GC type. |
| `globalObjectCount` | One context for the calling thread. |
| `protectedGlobalObjectCount` | Zero; protected globals are not separately counted. |
| `mimalloc` | Object with `arenaUsed`, `arenaReserved`, `gcMallocBytes`, and `gcMallocObjectCount`. |

All counters are finite, non-negative numbers; sizes are bytes. The snapshot
covers the calling thread's heap and does not force collection. It excludes free
slots and forwarding headers, but can include garbage awaiting collection or
unreclaimed arena residents. For comparisons, retain the objects of interest
and call `gc(true)` from `bun` before each measurement. The returned report is a
snapshot taken before allocating the report itself.

Only `heapStats` is implemented from this module.

Worker entries can also pass through small module-local helper chains:

```typescript,no-test
const workerUrl = (name: string) => new URL(`./${name}.ts`, import.meta.url);
function entry() { return workerUrl("worker"); }
const worker = new Worker(entry());
```

Helpers must have simple parameters, static string or URL arguments, and a body
containing only one return expression (including concise arrows). Supported
return expressions include string concatenation, static path operations, module
URLs, and bounded path registries. Reassigned bindings, effectful bodies, opaque
calls, and recursion remain unresolved. URL arguments can be passed through
helpers, but coercing them to strings is outside this static subset.

Collection must identify exactly one entry per Worker. Helper resolution is
bounded to 64 candidates, 64 expression levels, 4096 resolution steps, and 64 KiB
per path; unsupported or over-budget helpers emit a diagnostic and throw if the
Worker is constructed. The original filename expression still runs at runtime.
Static `file:` URLs are decoded before file lookup, including Bun embedded paths
such as `file:///$bunfs/root/worker.js` mapped through `--bunfs-root`.

## Node environment flags

`process.allowedNodeEnvironmentFlags` exposes the Node 26.8.1 option list for
feature detection. Its `has()` method accepts spellings such as `trace_warnings`
and `--inspect=9229`. The set ignores `add()`, `delete()` and `clear()`.
Like Node, `size` and `forEach()` count repeated aliases, while iteration yields
each flag once. Membership does not enable Node runtime options in a Perry binary.

## dns

`dns.lookup()` preserves the zone identifier of IPv6 literals such as
`fe80::1%lo0` and returns family 6 without querying the host resolver.

## child_process

A `spawn` listener can resolve a promise before the child delivers output.
Programs using `node:cluster` link the socket support needed for a worker's
stdio pipes even when they have no direct import of `node:net`.
`cluster.disconnect()` calls each worker's `disconnect` method and runs the
completion callbacks once all workers have disconnected.

On Unix, inheriting a closed descriptor in its own extra stdio slot leaves
the slot closed. Copying it to a different slot fails with `EBADF`.

```typescript,no-test
{{#include ../../examples/stdlib/other/snippets.ts:child-process}}
```

## node-pty (Pseudo-terminals)

A runtime-native pty (#6563), no N-API addon: on macOS and Linux,
`openpty`/`fork` with the slave as the child's controlling terminal; on
Windows, ConPTY. Importable as `node-pty`, the API-identical
`@lydell/node-pty` fork, and `bun-pty`, statically or via dynamic `import()`.
On other hosts `spawn` throws, which triggers consumers' non-pty fallback
paths.

`onData` delivers UTF-8 strings (multi-byte sequences split across reads are
reassembled); `onExit` fires `{ exitCode, signal }` with the numeric signal
for a signal death and `0` otherwise (`undefined` on Windows, as in
node-pty's Windows terminal). `bun-pty` keeps its own payload: a normal exit
fires `{ exitCode }` with no `signal` key. `kill()` defaults to `SIGHUP`
like node-pty. `TERM` in the child comes from `name`.

```typescript,no-test
import { spawn } from "node-pty";

const term = spawn("bash", [], {
  name: "xterm-256color",
  cols: 80,
  rows: 24,
  cwd: process.cwd(),
  env: process.env,
});

const sub = term.onData((data) => process.stdout.write(data));
term.onExit(({ exitCode, signal }) => {
  console.log(`exited: code=${exitCode} signal=${signal ?? "none"}`);
});

term.write("echo hello\n");
term.resize(120, 40);   // TIOCSWINSZ → child sees SIGWINCH
term.kill("SIGTERM");   // no argument = SIGHUP
sub.dispose();          // unsubscribe onData
```

## @parcel/watcher

Perry provides the low-level `@parcel/watcher` binding object and all eight
published platform-package names through one `notify`-backed native facade.
The pure-JavaScript `@parcel/watcher/wrapper` continues to compile normally;
its target-dependent platform `require` is folded to the native facade at
compile time. The behavior was checked against `@parcel/watcher` 2.5.1.

Subscriptions use FSEvents on macOS, inotify on Linux,
ReadDirectoryChangesW on Windows, and notify's native backend on other
supported systems. An unknown or unavailable requested backend falls back to
the platform default. Events are delivered on Perry's main thread in
coalesced batches: create followed by update remains one `create`, create
followed by delete disappears, and rename is `delete` for the old path plus
`create` for the new path. Backend overflow/rescan notifications trigger a
fresh tree snapshot and emit its diff.

`ignorePaths` are absolute path prefixes. `ignoreGlobs` are the regex sources
produced by the package's JS wrapper and match root-relative paths, including
dot-files. `unsubscribe` matches directory, callback identity, and normalized
options; it stops the native watcher and drains queued events before its
promise resolves, so no callback fires afterward. Live subscriptions keep the
event loop active. `writeSnapshot` and `getEventsSince` use the same snapshot
diff semantics as overflow recovery.

`subscribe` resolves to a subscription object, as the root package does:
`subscription.unsubscribe()` stops that one subscription and returns the same
promise `unsubscribe(dir, callback, options)` would.

## External native bindings

Two packages live in their own GitHub repos with their own semver — they're
imported by `bun add` like any npm package, but Rust-backed and compiled
natively via `perry-ffi`:

- **`@perryts/tursodb`** — Turso (libSQL fork) database client. See
  [PerryTS/tursodb-bindings](https://github.com/PerryTS/tursodb-bindings).
- **`@perryts/iroh`** — Iroh peer-to-peer networking. See
  [PerryTS/iroh-bindings](https://github.com/PerryTS/iroh-bindings).

Pure-TypeScript drivers compiled via `compilePackages`:

- **`@perryts/postgres`**, **`@perryts/mysql`**, **`@perryts/mongodb`**, **`@perryts/redis`** — wire-protocol clients that
  also run on Node.js and Bun unchanged.

See [Native Bindings — Overview](../native-libraries/overview.md) for the
contract these external packages follow.

## Next Steps

- [Overview](overview.md) — All stdlib modules
- [File System](fs.md) — fs and path APIs
- [Native Bindings](../native-libraries/overview.md) — Authoring your own
