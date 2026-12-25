# Standard Library Overview

Perry compiles supported npm packages and Node.js APIs to native code — no
JavaScript runtime involved. Shared runtime APIs have native implementations;
ordinary JavaScript and TypeScript dependencies should be compiled from their
upstream source.

## How It Works

```typescript
{{#include ../../examples/stdlib/overview/snippets.ts:imports}}
```

Perry recognizes these imports at compile time. Today, many route to
standalone `perry-ext-*` Rust compatibility shims backed by the stable
[`perry-ffi` ABI](../native-libraries/abi.md); a few older Node.js built-ins
still live in `perry-stdlib`. These shims expose documented supported surfaces
and remain available during migration, but most ordinary packages are intended
to move to upstream-source compilation. See the
[binding governance inventory](../native-libraries/governance.md) for each
crate's disposition and
[zero-config bindings and faithfulness](../native-libraries/zero-config-and-faithfulness.md)
for compatibility guarantees.

## Supported Packages

### Networking & HTTP

- **node:net** TCP servers accept `server.listen(port, host, backlog, callback)`. A function in the final argument position runs once when the server starts listening. The server looks up `this._listen2` after normalizing the arguments, so wrappers on the instance or `Server.prototype` can forward to the original method. In a cluster worker, corresponding shared TCP listeners use the same port, including when requesting port zero. SCHED_RR distributes accepted connections in the primary. SCHED_NONE lets workers accept on the shared socket.
  On WASI, a listening TCP server or a socket that is reading keeps the event loop alive. `unref()` releases that reference. Pending connect, write, shutdown and close requests keep the loop alive until they complete, even after `unref()`.
- **node:http** / **node:https** / **node:http2** — Node.js stdlib HTTP server modules + WebSocket upgrade dispatch (issue #577). The full `IncomingMessage` / `ServerResponse` surface plus TLS via rustls and HTTP/2 via ALPN. See [HTTP & Networking](http.md#nodejs-compatibility--nodehttp--nodehttps--nodehttp2).
- **hono** — runtime-agnostic web framework. `app.fetch` works end-to-end via `compilePackages`, and long-lived native servers can adapt it through `node:http` or `@perryts/hono-server`. See [HTTP & Networking → Hono](http.md#hono); the old link gap was closed in [#589](https://github.com/PerryTS/perry/issues/589).
- **fastify** — HTTP server framework (native binding, separate from node:http).
- **axios** — HTTP client.
- **node-fetch** / **fetch** — HTTP fetch API.

### Databases
- **mysql2** — MySQL client
- **pg** — PostgreSQL client
- **bun:sqlite** / **node:sqlite** / **better-sqlite3** — SQLite, backed by Perry's native engine

### Cryptography
- **bcrypt** — Password hashing
- **argon2** — Password hashing (Argon2)
- **jsonwebtoken** — JWT signing/verification
- **crypto** — Node.js crypto module

### Utilities
- **dayjs** / **moment** — Date manipulation
- **uuid** — UUID generation
- **nanoid** — ID generation
- **validator** — String validation

### Other
- **sharp** — Image processing
- **zlib** — Compression
- **cron** — Job scheduling
- **worker_threads** — Background workers
- **exponential-backoff** — Retry logic
- **async_hooks** — AsyncLocalStorage
- **perry/container** — OCI container management
- **perry/compose** — Multi-container orchestration

### Node.js Built-ins
- **fs** — File system
- **path** — Path manipulation
- **child_process** — Process spawning
- **crypto** — Cryptographic functions

## Binary Size

Perry automatically detects which stdlib features your code uses:

| Usage | Binary Size |
|-------|-------------|
| No stdlib imports | ~300KB |
| fs + path only | ~3MB |
| Full stdlib | ~48MB |

The compiler links only the required runtime components.

### External native bindings

Two packages live in their own GitHub repos with their own semver but
plug into the same well-known registry:

- **`@perryts/tursodb`** — Turso (libSQL fork) database client.
  [PerryTS/tursodb-bindings](https://github.com/PerryTS/tursodb-bindings).
- **`@perryts/iroh`** — Iroh peer-to-peer networking.
  [PerryTS/iroh-bindings](https://github.com/PerryTS/iroh-bindings).

Pure-TypeScript drivers compiled via `compilePackages` (no Rust):

- **`@perryts/postgres`** — pg-compatible wire-protocol driver.
- **`@perryts/mysql`** — mysql2-compatible wire-protocol driver.
- **`@perryts/mongodb`** — mongodb-compatible wire-protocol driver.
- **`@perryts/redis`** — Redis / Valkey RESP2 + RESP3 wire-protocol driver.

Each of these also runs unmodified on Node.js / Bun. See
[Native Bindings — Overview](../native-libraries/overview.md) for
the contract they follow.

## compilePackages

For npm packages not natively supported, you can compile pure TypeScript/JavaScript packages natively:

```json
{
  "perry": {
    "compilePackages": ["@noble/curves", "@noble/hashes"]
  }
}
```

See [Project Configuration](../getting-started/project-config.md) for details.

## JavaScript Runtime Fallback

For packages that can't be compiled natively (native addons, dynamic code, etc.), Perry includes a QuickJS-based JavaScript runtime as a fallback. The exact API surface is internal-only today; the import below is illustrative:

```text
import { jsEval } from "perry/jsruntime"; // illustrative — not yet a public export
```

## Next Steps

- [File System](fs.md)
- [HTTP & Networking](http.md)
- [Databases](database.md)
- [Cryptography](crypto.md)
- [Containers](container.md)
- [Utilities](utilities.md)
- [Other Modules](other.md)
