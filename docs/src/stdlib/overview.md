# Standard library

This page shows where a program finds common functions: in Node.js modules, in npm packages, or in
Perry's own modules. Nothing here has to be installed next to the finished program.

```typescript
{{#include ../../examples/stdlib/overview/snippets.ts:imports}}
```

## Node.js modules

All built-in modules can be imported, see [Node.js modules](node-modules.md) for the limits.

| Subject | Page |
|---|---|
| Files and folders | [File system](fs.md) |
| HTTP servers and clients, sockets, WebSocket | [HTTP and networking](http.md) |
| SQLite, PostgreSQL, MySQL, Redis, MongoDB | [Databases](database.md) |
| Hashes, signatures, passwords, tokens | [Cryptography](crypto.md) |
| Certificates | [TLS and certificates](tls.md) |
| Workers | [Workers](worker-threads.md) |
| Child processes, terminals, images, PDF files | [Other modules](other.md) |

## Perry's modules

| Module | What it is for |
|---|---|
| `perry/ui` | [Windows and widgets](../ui/overview.md) |
| `perry/tui` | [Programs in a terminal](../tui/overview.md) |
| `perry/thread` | [Threads](../threading/overview.md) |
| `perry/gc` | [When memory is freed](memory.md) |
| `perry/system`, `perry/audio`, `perry/media`, `perry/background` | [Functions of the device](../system/overview.md) |
| `perry/container`, `perry/compose` | [Containers](../container/overview.md) |
| `perry/i18n` | [Translations](../i18n/overview.md) |
| `perry/updater` | [Updates in your apps](../updater/overview.md) |
| `perry/tools` | [Tools for AI agents](../tools/overview.md) |
| `perry/plugin` | [Plugins](../plugins/overview.md) |
| `perry/native`, `perry/component` | [Native code](../native-libraries/overview.md) |
| `perry` | [Embedded files](../cli/embedding.md) |

The [API reference](../api/reference.md) lists every function of every module.

## npm packages

Perry compiles the packages that the program imports, see [npm packages](../packages/porting.md).
The maintainers of Perry also publish these on npm. The database drivers are plain TypeScript and
run on Node.js too:

| Package | What it is |
|---|---|
| `@perryts/postgres`, `@perryts/mysql`, `@perryts/mongodb`, `@perryts/redis` | Database drivers |
| `@perryts/tursodb` | Client for Turso, a native binding |
| `@perryts/iroh` | Peer-to-peer connections with Iroh, a native binding |
