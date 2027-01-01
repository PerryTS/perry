# HTTP and networking

This page shows servers, requests and WebSockets. `node:http`, `node:https`, `node:http2`, `node:net`,
`node:dgram` and `fetch` need no package.

```typescript,no-test
{{#include ../../examples/stdlib/http/snippets.ts:node-http-server}}
```

## Requests

```typescript,no-test
{{#include ../../examples/stdlib/http/snippets.ts:fetch-api}}
```

`fetch` reads a body that is a stream to its end before it sends the request. To upload a large file
piece by piece, use `http.request`.

## Encrypted servers

`node:https` takes the key and the certificate as PEM text. For HTTP/2, use `createSecureServer` of
`node:http2`; the same port also answers HTTP/1.1:

```typescript,no-test
{{#include ../../examples/stdlib/http/snippets.ts:node-http2-server}}
```

A stream of a `node:http2` server sends a file with `stream.respondWithFile(path, headers, options)`, or
with `respondWithFD()` for one that is open. It reads the file as fast as the client takes it.

Own authorities, client certificates and algorithms are in [TLS and certificates](tls.md).

## Blocked addresses

A `net.BlockList` holds addresses, ranges and subnets. Servers of `net`, `tls`, `https` and `http2` take
one as `blockList` and close a connection from an address that it holds. `net.connect`, `new net.Socket`,
`http` requests and their `Agent`, and `http2.connect` to an `http:` address take it too: they dial no such
address, and fail with `ERR_IP_BLOCKED`. A rule that you add later counts for the next connection.

```typescript,no-test
import net from "node:net";

const blockList = new net.BlockList();
blockList.addSubnet("10.0.0.0", 8);
net.createServer({ blockList }, (socket) => socket.end("hello")).listen(8080);
```

A rule for an IPv4 address also holds for its IPv6 form, `::ffff:10.0.0.1`. For UDP,
`dgram.createSocket` takes `receiveBlockList` and `sendBlockList`. As in Node.js, `http.createServer`,
`tls.connect` and `https` requests do not read the option.

## WebSocket

The global `WebSocket` is a client, as in browsers and Node.js:

```typescript,no-test
const socket = new WebSocket("wss://example.com/feed");
socket.onopen = () => socket.send("hello");
socket.onmessage = (event) => console.log(event.data);
```

For a server, use the npm package `ws`:

```typescript,no-test
import { WebSocketServer } from "ws";

const server = new WebSocketServer({ port: 8080 });
server.on("connection", (socket) => {
  socket.on("message", (data) => socket.send(`echo: ${data}`));
});
```

## Web frameworks

Frameworks come from npm and are compiled into the program, see
[npm packages](../packages/porting.md). Hono:

```typescript,no-test
import { Hono } from "hono";
import { serve } from "@hono/node-server";

const app = new Hono();
app.get("/", (c) => c.json({ ok: true }));
serve({ fetch: app.fetch, port: 3000 });
```

Fastify:

```typescript,no-test
{{#include ../../examples/stdlib/http/snippets.ts:fastify-server}}
```

`axios` works in the same way. For object storage such as Amazon S3, Cloudflare R2 or MinIO,
`@bradenmacdonald/s3-lite-client` is a small package that compiles without changes.

## Differences from Node.js {#differences}

**Servers**

- `createServer` takes the option `ServerResponse`, but not `IncomingMessage`.
- A server refuses an HTTP/1.1 request with two `Host` fields with status 400, also with
  `requireHostHeader: false`. Node.js takes the first one.
- `maxHeaderSize` counts the same bytes as in Node.js: the request target and the names and values of
  the fields, 16 KiB by default, as the server has it when a connection starts. A server also refuses
  a request with more than 128 fields, with more than 16 KiB of bytes that do not count, such as the
  blanks ahead of a value, or with a line more than 64 bytes longer than `maxHeaderSize`, or than
  16 KiB where `maxHeaderSize` is smaller. An `http2` server with `allowHTTP1` always uses the default.
- `tls` and `http2` servers do not take `ipv6Only`, and cannot listen on a file descriptor or on the
  handle of another server.
- `http2`: an `'error'` of a session that nobody listens to does not end the program. The request and
  response of the compatibility API keep the limit of `setMaxListeners()`, but more listeners than
  that give no warning.
- A stream of `http2` is a `Duplex` without `_readableState` and `_writableState`. An `emit` that the
  program puts on a server, a session or a stream is not called for the events of Perry itself.
  The prototypes of a server and of a stream have some members of their own, such as `on`, `write` and
  `listen`, that Node.js inherits from `Duplex` and `net.Server`. `stream.session` keeps the session after
  `'close'`, where Node.js reads `undefined`.
- `http2.connect` does not call the `createConnection` of its options, and the constructors of
  servers, sessions and streams, which `node:http2` does not export, cannot be extended.
- A connection of an `http2` server holds at most 10,000 streams at once, also with a larger
  `maxConcurrentStreams`; the next one is refused. `maxSessionMemory` bounds them, and the responses
  that wait for a client, as in Node.js. Request bodies that nobody reads stop the whole connection
  at that size, or at 100 full stream windows where that is more.
- A session of an `http2` server or client holds at most 1000 acknowledgements of PING and SETTINGS
  that wait to be sent, as in Node.js: one more ends it with `ERR_HTTP2_ERROR`, `errno` -904.
- `maxSessionInvalidFrames` of an `http2` server, 1000 by default, counts the requests above
  `maxConcurrentStreams`. A request with an invalid header ends its session at once, where Node.js
  counts it too.
- `maxSettings` of an `http2` server or client, 32 by default, is the most entries that a SETTINGS frame
  of the peer may have, as in Node.js. `http2.connect(url, { settings })` names the settings of the
  client in its first frame. `session.setLocalWindowSize()` resizes the window of the connection.
- `session.socket` of an `http2` client has the addresses, the state and the byte counts of the
  connection, and what the program writes to it, but no methods of a socket such as `on`.
- `emit('connection', socket)` of an `http2` server serves a `net.Socket` that the program accepted
  itself, also after `unshift()` put its first bytes back. A TLS socket, another `Duplex` and a server
  of `createSecureServer` are not served: the call returns `false` when no listener of the program
  heard it, where Node.js returns `true`.
- The headers of an `http2` server and client have no `http2.sensitiveHeaders`, and those that a program
  marks with it are sent as ordinary ones.
- An invalid entry of the `origins` option of an `http2` server throws when the server
  is made, not when the first client connects.
- An `http2` server also takes its address from `listen({ port, hostname })`, where Node.js listens
  on every address.

**Clients**

- A response has no `setTimeout` and no `wrap`. Use `request.setTimeout`.
- There is no `MaxListenersExceededWarning` for a response, and no `'newListener'` or
  `'removeListener'` event.
- `maxHeaderSize`, `insecureHTTPParser` and `joinDuplicateHeaders` of a request are checked and shown
  on `request`, but do not change how its response is read.
- The `readableHighWaterMark` of `new net.Socket()` is checked, but has no effect.
- The `timeout` option of `globalAgent` does not make a request emit `'timeout'`.
- `agent._sessionCache` holds only what your program puts there.
- A socket that your own `createConnection` returns must be a `net.Socket` or `tls.TLSSocket`.
- An idle connection is used again only for the same host, port and TLS options, whatever `getName`
  returns.
- A request that takes an idle connection just as the server closes it fails with `ECONNRESET`, as in
  Node.js. Check `request.reusedSocket` and send it again.
