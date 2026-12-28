# HTTP & Networking

Perry natively implements HTTP servers, clients, and WebSocket support.

## Node.js compatibility — `node:http` / `node:https` / `node:http2`

Perry exposes a faithful subset of Node.js's stdlib HTTP server modules
on top of turnloop (Perry's event loop), rustls and turnloop-websocket. The whole shape — handler
signature, IncomingMessage / ServerResponse properties + methods,
TLS opts, ALPN-negotiated HTTP/2, WebSocket upgrade dispatch — works
unmodified, so unmodified Node servers (Express / Koa / Polka / hono via
`@hono/node-server` / etc.) compile and run natively (issue #577).

An HTTP/2 client stream interrupted by a lost session reports
`NGHTTP2_CANCEL` in `rstCode` even if the peer sent a graceful GOAWAY.
Streams that have already received their complete response can finish normally.

### `http.createServer(handler)`

```typescript,no-test
{{#include ../../examples/stdlib/http/snippets.ts:node-http-server}}
```

Supported on `IncomingMessage`: `.method`, `.url`, `.headers`,
`.rawHeaders`, `.httpVersion`, `.complete`, `.aborted`, `.destroyed`,
`.socket.remoteAddress`, `.socket.remotePort`, `.on('data'|'end'|'close'|
'error', cb)`, `.read()`, `.pause()`, `.resume()`, `.destroy()`.

Supported on `ServerResponse`: `.statusCode` (get/set),
`.statusMessage` (set), `.setHeader/.getHeader/.removeHeader/.hasHeader/
.getHeaders/.getHeaderNames`, `.headersSent`, `.writableEnded`,
`.writableFinished`, `.writeHead(status, msg?, headers?)`,
`.write(chunk, encoding?, callback?)`, `.end(chunk?)`, `.flushHeaders()`,
`.on('finish'|'close', cb)`. Auto Content-Length on `.end()` when no
`Transfer-Encoding` was set.

A header, trailer or early hint with a character that HTTP does not allow, such
as a line break, throws `ERR_INVALID_CHAR` or `ERR_INVALID_HTTP_TOKEN`; a bad
`link` hint throws `ERR_INVALID_ARG_VALUE`. A `statusMessage` is checked when the
head is written. On a client request, `options.headers` and `setHeader()` check
the same way.

`createServer({ ServerResponse: MyResponse }, handler)` constructs each HTTP/1
response from that class. The `IncomingMessage` option is not supported yet.

`server.on('clientError', (error, socket) => …)` receives parse failures
(`HPE_*`), `ERR_HTTP_REQUEST_TIMEOUT` and socket errors, and owns the socket.
Without a listener the server answers 400, 408 or 431 and closes.

### Client requests (`http.request`)

A request opens its connection when it is created. Its head and what each
`write()` gives leave as Node sends them: one chunk per `write()`, one for all
that a `cork()` holds, and a `Content-Length` when `end(chunk)` is the whole
body. The body is never kept once the socket has it, so `write()` returning
`false`, `'drain'`, `writableLength` and the callback of a `write()` pace a large
upload. `req` also has `appendHeader`, `setHeaders`, `addTrailers`,
`clearTimeout`, `setNoDelay`, `setSocketKeepAlive`, `headersSent`,
`writableCorked`, `writableNeedDrain` and `writableFinished`, and emits
`'continue'`, `'information'`, `'finish'` and `'drain'`. `'timeout'` only tells
that the socket was quiet for that long; the program decides what ends.

### Client responses (`http.get` / `http.request`)

The `IncomingMessage` a client request's callback receives carries the Readable
and EventEmitter members as callable methods and as property reads (`typeof`,
`in`, a detached `const p = res.pipe; p.call(res, dest)`): `on`, `once`,
`addListener`, `prependListener`, `prependOnceListener`, `off`,
`removeListener`, `removeAllListeners`, `emit`, `listenerCount`, `listeners`,
`rawListeners`, `eventNames`, `setMaxListeners`, `getMaxListeners`, `pipe`,
`unpipe`, `read`, `pause`, `resume`, `isPaused`, `setEncoding`, `unshift` and
`destroy`. Listeners run with `this` set to the response, `emit('error')` with
no listener throws, and `unpipe` emits `'unpipe'` on each destination. A fresh
response lists Node's internal `'end'` listener (`listenerCount('end')` is 1).
`for await` reads the body, `iterator({ destroyOnReturn })` included, and a
response that is cut throws `ECONNRESET` there.

Two members are absent (`typeof` reads `undefined`):

- `res.setTimeout(ms[, cb])`: use `req.setTimeout` or `res.socket.setTimeout`.
- `res.wrap(stream)`. It would feed a second, old-style source into a response
  whose body already comes from its socket.

Not reproduced: the `MaxListenersExceededWarning`, `'newListener'` and
`'removeListener'` events, and the `'data'`/`'end'` listeners Node's `pipe`
adds to the source (`listenerCount('data')` does not count pipe destinations).

### Live request and response prototypes

HTTP/1 handler arguments inherit from `http.IncomingMessage.prototype` and
`http.ServerResponse.prototype`. HTTP/2 compatibility handlers use
`http2.Http2ServerRequest.prototype` and `http2.Http2ServerResponse.prototype`.
`Object.getPrototypeOf`, `instanceof`, and inherited `constructor` reads expose
those identities, and helpers added to the prototypes are available on live
messages.

Prototype replacements and patched methods take precedence over inherited
native members. `Object.setPrototypeOf(message, null)` removes inherited
members, not own properties: for example, an HTTP/1 request retains its own
`method`, whereas an HTTP/2 compatibility request's inherited `method` is no
longer available. Restore the original prototype before using its methods again.

### `https.createServer({ key, cert }, handler)`

```typescript,no-test
{{#include ../../examples/stdlib/http/snippets.ts:node-https-server}}
```

Both `key` and `cert` are PEM strings (PKCS#8 / RSA / EC keys + multi-cert
chains all parse). ALPN defaults to `http/1.1` only — programs that want
HTTP/2 should reach for `node:http2`'s `createSecureServer` (which always
advertises `[h2, http/1.1]`).

### Agents

`req.agent` is the agent a request runs on: `options.agent`, else the module's
current `globalAgent`. A request whose protocol its agent does not speak throws
`ERR_INVALID_PROTOCOL`, so `http.request("https://...")` needs an `https.Agent`,
as in Node. An agent's `defaultPort` is the port of a request that names none;
as in Node, a URL that spells out its scheme's own port (`http://host:80/`) names
none, and `port: 80` in the options does.

Each `https.Agent`, an instance of a subclass included, resumes only its own TLS
sessions, and only for the same server name, port and TLS options. A request with
`agent: false` resumes none, and `maxCachedSessions: 0` turns resumption off. Unlike Node, Perry keeps those sessions in the TLS library:
`agent._sessionCache` and its methods work, but hold only what the program puts
there. `ALPNProtocols` on the request or the agent is what the client offers;
without it, none is.

A program can open the connections itself, as in Node:

- `http.Agent.prototype` has `addRequest`, `createSocket`, `createConnection`,
  `removeSocket`, `keepSocketAlive`, `reuseSocket`, `getName` and `destroy`. A
  request calls the method its Agent answers with, however the program put it
  there: a subclass, an assignment, `Object.assign`, `Object.setPrototypeOf` or a
  patched prototype. One that is not a function throws a `TypeError`. A request
  that waits for `maxSockets` calls the methods as they are when its turn comes.
  `createConnection` returns the socket or passes it to its callback.
- `agent.sockets`, `agent.freeSockets` and `agent.requests` are the Agent's own
  record. What the program adds to them or takes out counts, and `maxSockets`
  looks at what they hold when a request arrives: a `createSocket` that has not
  answered yet does not count.
- An Agent is an `EventEmitter`, `http.globalAgent` and `https.globalAgent`
  included. It emits `'free'` for each socket whose request ended, and the
  listener that keeps, hands on or closes that socket is an ordinary one:
  `agent.removeAllListeners("free")` takes it off. When a socket closes, the
  Agent's `removeSocket` runs. A socket serves the next request only after the
  program read the response before it.
- On WASI, before reusing a socket the Agent checks for unread data, an
  end of stream or a socket error. If any is pending, it discards the socket.
- A request that takes a kept socket just as the server closes it fails with
  `ECONNRESET`; it is not sent again. `req.reusedSocket` tells the program that
  it may retry.
- Perry differs in one thing here: `globalAgent`'s `options.timeout` does not make
  a request emit `'timeout'`.
- An object that inherits from an Agent (`Object.create(agent)`), at any depth, is
  an Agent and shares its pool.
- An Agent's `options.timeout` is the one of each of its requests, also where a
  `createConnection` leaves it out of `net.connect`, which in Node turns it off.
- `agent: false` runs the request on a new Agent of `globalAgent`'s class, so
  what the program did to that class applies there too.
- An `options.agent` that is no `http.Agent` needs an `addRequest(req, options)`,
  which answers with `req.onSocket(socket)`. Without one the request throws
  `ERR_INVALID_ARG_TYPE`.
- `options.createConnection` serves a request that names no agent. In the options
  it gets, `path` is the one of the socket: `socketPath`, or `undefined` for a
  TCP connection. The path of the request is not there.
- An Agent's own options win over the request's, as in Node: `lookup`, `family`,
  `host`, `port` and `socketPath` decide where it connects, and an `https.Agent`'s
  `key`, `cert`, `pfx`, `secureContext`, TLS versions, `ciphers`, `sigalgs` and
  `ecdhCurve` are the ones it offers.
  `agent.options.rejectUnauthorized` counts as it is when a request is made; a
  `ca` or `checkServerIdentity` set after the Agent was made does not.

Such a request runs only on the socket it is given. A thrown error, an error
passed to the callback or no answer at all never makes Perry connect by itself.
`NODE_USE_ENV_PROXY=1` applies when the Agent leaves the connection to the
built-in `createConnection`, inherited or called through `super`, and not to a
socket the program opens. An idle socket is reused only for the host, port and TLS
options it was opened for, whatever `getName` returns. The socket has to be a `net.Socket` or a
`tls.TLSSocket`: another `Duplex` fails the request with
`ERR_INVALID_RETURN_VALUE`. For an `https:` request Perry puts TLS on a socket
that has none.

### Server certificates a client accepts

`tls.connect`, `https.request` / `https.get` and `http2.connect` accept and
refuse a server's certificate as Node does, and a refusal has Node's `err.code`:

- `ca` replaces the default roots, which are the operating system's. A falsy
  `ca` (`undefined`, `null`, `""`, `0`) keeps them; `[]` trusts nothing.
- The chain must end in a self-signed certificate that is trusted. An
  intermediate alone in `ca` is not enough.
- Every issuer must be a CA whose key usage, when present, allows signing. A
  server's own certificate may be a CA too.
- A certificate that cannot be read, or with an extension that cannot, makes no
  chain.
- The host is compared with the DNS names of the certificate, or with its Common
  Name when it lists none. One `*` may stand for part of the first label, when at
  least two labels follow it. A `checkServerIdentity` function replaces this
  comparison, and is called only for a trusted chain. `http2.connect` calls it
  before any request leaves.
- Only `rejectUnauthorized: false` accepts a server that Node would refuse; any
  other value, such as `0`, checks it.
- `fetch` and `WebSocket` trust what `tls.setDefaultCACertificates()` sets, from
  the next connection on.
- With `rejectUnauthorized: false` the connection opens and
  `socket.authorizationError` holds the code. A certificate that cannot be read
  ends the connection all the same.
- The error for another host's certificate, `ERR_TLS_CERT_ALTNAME_INVALID`, has
  `reason`, `host` and `cert`.
- TLS options of an `https.Agent` win over the same options of the request.
- A `secureContext` replaces the options that `tls.createSecureContext` takes, such
  as `ca`, `cert`, `key` and the versions: the same options beside it do nothing.
- `minVersion`, `maxVersion`, `secureProtocol`, `tls.DEFAULT_MIN_VERSION` and
  `tls.DEFAULT_MAX_VERSION` limit the versions. A client left without TLS 1.2 and
  1.3 fails with `ERR_SSL_NO_PROTOCOLS_AVAILABLE`.
- `tls.setDefaultCACertificates()`, `tls.DEFAULT_CIPHERS` and
  `tls.DEFAULT_ECDH_CURVE` count for `https` requests too. The last two do not
  reach `fetch` and `WebSocket`.

`fetch` and `WebSocket` judge a certificate by the same rules. They trust
Mozilla's roots and those of `NODE_EXTRA_CA_CERTS`.

A client certificate is given as `cert` and `key`, each one text or an array with
one of each type, or as `pfx`. A key can be encrypted, with its `passphrase`
beside it or in `{ pem, passphrase }`, when it is a PKCS#8 file (`BEGIN ENCRYPTED
PRIVATE KEY`); the older format with a `Proc-Type` line throws
`ERR_FEATURE_UNAVAILABLE_ON_PLATFORM`.

These options choose the algorithms, with OpenSSL's names and errors:

| Option | What Perry has |
| --- | --- |
| `ciphers`, TLS 1.3 | `TLS_AES_256_GCM_SHA384`, `TLS_CHACHA20_POLY1305_SHA256`, `TLS_AES_128_GCM_SHA256` |
| `ciphers`, TLS 1.2 | `ECDHE-ECDSA-` and `ECDHE-RSA-` with `AES256-GCM-SHA384`, `AES128-GCM-SHA256` and `CHACHA20-POLY1305` |
| `sigalgs` | RSA PKCS#1 and RSA-PSS with SHA-256, SHA-384 or SHA-512, ECDSA with P-256, P-384 or P-521 (no server key can be P-521), Ed25519 |
| `ecdhCurve` | X25519, P-256 and P-384 |
| `secureOptions` | `SSL_OP_NO_TLSv1_2` and `SSL_OP_NO_TLSv1_3`; nothing else in it changes what a client accepts |

Anything else OpenSSL has, such as CBC and DHE ciphers, SHA-1 signatures, the
P-521 curve and ML-KEM, is left out of a list as if the server did not support it. A list with
nothing left throws. So does a security level above 2 (`@SECLEVEL=3`).

A client with a `crl`, a `pskCallback`, a `clientCertEngine` or a
`privateKeyEngine` throws: Perry supports none of them.

`socket.getPeerCertificate(true)` and the certificate that `checkServerIdentity`
receives have an `issuerCertificate`: the issuer among the certificates the
server sent, else among the trusted ones. A self-signed certificate is its own
issuer, and one whose issuer is unknown has no such property. Unlike Node, Perry
does not take a certificate for the issuer because it has the issuer's name: its
key must have made the signature. Only on a connection that is not `authorized`
can an issuer appear whose signature Perry has no algorithm to check. The default roots
are the operating system's, so a chain can end in a root that Node's own list
does not have; pin the server's or an intermediate's `fingerprint256` rather than
the last certificate when `ca` is not set.

Not supported: a peer whose certificate has an Ed448 key is refused, even with
`rejectUnauthorized: false`. Perry cannot check that it holds the key, so its
certificate could be a copy of another server's.

### Client certificates a server accepts

`https.createServer`, `http2.createSecureServer` and `tls.createServer` ask a
client for a certificate with `requestCert: true`, and judge it as Node does:

- A client without a certificate, or with one that does not lead to `ca`, is
  refused with `'tlsClientError'`. With `rejectUnauthorized: false` it is let
  in: check `authorized` and `authorizationError` on its socket.
- Without `requestCert`, `authorized` is always `false`.
- `ca` follows the rules above, and without it a client certificate must lead to
  the operating system's roots.
- `server.setSecureContext()` and `server.addContext()` replace the certificate
  and the `ca` for the connections after them. A resumed session is judged again.
- `requestCert` and `rejectUnauthorized` do not count in `setSecureContext` or
  `addContext`. `https` and `http2` servers take only own options; `tls` servers
  also take inherited ones.
- A context given to `addContext` serves the certificate of its last `key` and
  judges with its own `ca`, or with the default roots. Without a certificate for
  that key it is ignored: the server's certificate and `ca` stay.
- `setSecureContext` takes options. As in Node, a `SecureContext` has none, and
  after it every handshake fails.
- In a name given to `addContext`, `*` stands for any characters but a dot, and
  the last name that matches wins. A name with `(`, `)` or `|` throws
  `ERR_FEATURE_UNAVAILABLE_ON_PLATFORM`.

`key` and `cert` may be arrays with a pair of each type (RSA, ECDSA, Ed25519):
each client gets the certificate that it can check. A `pfx` and a key with a
`passphrase` work as in a client.

`getPeerCertificate(true)` follows the rules above. Its trusted issuers are those
of the context that judged the client, also after `addContext`, where Node looks
in the server's first context.

`minVersion`, `maxVersion` and `secureProtocol` limit the versions. Options that
allow neither TLS 1.2 nor 1.3 throw `ERR_FEATURE_UNAVAILABLE_ON_PLATFORM`; Node
starts such a server, which refuses every modern client.

A client that leaves before the TLS handshake is finished is reported with
`'tlsClientError'` (`ECONNRESET`), and one that does not finish it in
`handshakeTimeout` milliseconds (120 seconds by default) is dropped with
`ERR_TLS_HANDSHAKE_TIMEOUT`. The same holds for `tls.createServer`, where Node
only reports the slow client and leaves its socket open.

`ciphers`, `sigalgs`, `ecdhCurve` and `secureOptions` limit the clients of a
server as in Node, with the algorithms of the table above. The server's order of
ciphers counts, unless `honorCipherOrder` is `false`. These options do nothing in a
context of `addContext()`, as in Node, but `setSecureContext()` replaces them.

The three kinds of server have `getTicketKeys()`, `setTicketKeys()` and the
options `ticketKeys` and `sessionTimeout`. Two Perry servers with the same 48
bytes resume each other's sessions; a Perry server and a Node one do not, because
their tickets have different formats. With `SSL_OP_NO_TICKET` no session is
resumed. `setSecureContext()` makes new random keys, which ends the sessions of the
old context, unless the server got `ticketKeys` as an option.

`getConnections(callback)` counts the open connections of every kind of server.

Not supported with `requestCert`: `crl` and `SNICallback`, and `ALPNCallback` on
a `tls` server, throw `ERR_FEATURE_UNAVAILABLE_ON_PLATFORM`, because ignoring them would let in clients
that Node refuses. A `pskCallback` always throws. `dhparam`, `sessionIdContext`,
`certificateCompression`, `enableTrace` and the `ALPNCallback` of `https` and
`http2` servers are ignored.

Without `requestCert`, the `SNICallback` and `ALPNCallback` of a `tls` server run
only for clients of the same process that connect directly. They run when the
client starts, and what they choose, `socket.setKeyCert()` included, is for that
client only. Node holds the handshake until `SNICallback` answers. Perry ignores an
answer or an error that comes after the client's first message arrived: the
client gets the certificate of the last matching `addContext()` name, or else the
server's. So do not rely on `SNICallback` to refuse clients.

### Secrets of a TLS connection

`socket.exportKeyingMaterial(length, label[, context])` gives the value of RFC 5705
(TLS 1.2) and RFC 8446 (TLS 1.3), the same at both ends and as in Node and OpenSSL.
It works on the sockets of `tls` and `https`, of clients and servers.

These have no value in Perry, because its TLS library does not give it out:

- `getSession()`, `getFinished()` and `getPeerFinished()` return `undefined`, as
  Node does before the handshake. A program that calls a method of the result
  has to check it first.
- The `session` option of `tls.connect` is ignored. `isSessionReused()` tells a client
  whether its connection resumed a session, which an `https.Agent` does with its own;
  a server always reads `false`.

### `http2.createSecureServer({ key, cert }, handler)`

```typescript,no-test
{{#include ../../examples/stdlib/http/snippets.ts:node-http2-server}}
```

Driven through `hyper-util`'s `auto::Builder`, so an HTTP/1.1 client
(curl without `--http2`) and an HTTP/2 client (curl with `--http2`)
hit the same handler over the same port.

An HTTP/2 request reaches the handler and `'stream'` listeners with its headers,
and its body follows as it arrives. A body that nobody reads holds the client
back at one window (64 KB) and takes no more memory. When the answer has ended
and nothing read the body, the stream is closed without an error, as in Node.

A client that resets more than 1000 streams at once, or 33 each second after
that, loses its connection with a GOAWAY, as in Node. The options
`streamResetBurst` and `streamResetRate` of the server change the two numbers,
and only take effect together. A client that sends more than its window allows
loses its connection too.

### `server.listen()` of `tls` and `http2` servers

`tls.createServer()` and `http2.createSecureServer()` servers take the arguments
Node takes: `listen(port, host, backlog, callback)`, `listen(path)`, and an
options object with `port`, `host`, `path`, `backlog`, `exclusive`, `reusePort`
and `signal`. A failed bind gives `'error'` with Node's `code`, `errno`,
`syscall`, `address` and `port`, and `close()` removes the socket file of a path.

Not supported: `ipv6Only`, and listening on a descriptor or another server's
handle, which throws.

Two differences from Node are deliberate:

- An `http2` server also takes its host from `listen({ port, hostname })`, and
  from a string after another argument, as in `listen({ port }, host)`. A `tls`
  server takes the last form too. Node ignores them and listens on every
  address.
- `close()` of a server on a path removes only the socket file that the server
  created. Node removes whatever file has that name then, also after
  `process.chdir()` or when another program replaced it.

### `http2.connect(url)` and `session.request(headers)`

A request stream reads and writes piece by piece, as in Node: each `write()`
goes out when it is called, `write()` returns `false` and `'drain'` follows when
the server does not keep up, and each `'data'` arrives as the server sends it. A
paused reader holds the server back, so an unread response does not fill the
memory. A reset gives `'aborted'` and, for a code other than `NO_ERROR` and
`CANCEL`, an `'error'`, after the data that came before it.

`server.close()` lets the open streams and the clients still in the TLS
handshake finish. Not supported: `setMaxListeners()` keeps no limit, and a
session `'error'` that nobody listens to does not end the program.

### WebSocket upgrade — `Server.on('upgrade', (req, wsId, head) => …)`

```typescript,no-test
{{#include ../../examples/stdlib/http/snippets.ts:node-http-ws-upgrade}}
```

The HTTP/1.1 server detects `Upgrade: websocket` in the request,
performs the handshake server-side (Sec-WebSocket-Accept derived via
tungstenite's `derive_accept_key`), then registers the upgraded stream
in perry-ext-ws's connection map. The TS-side `wsId` argument is
already a fully-connected client — drive it via the standard
`wsId.on('message', cb)` / `wsId.send(msg)` / `wsId.close()` surface
that standalone `WebSocketServer({ port })` clients use.

## Hono

[Hono](https://hono.dev/) is a runtime-agnostic web framework whose only
required interface is `app.fetch(req: Request) → Promise<Response>`. Add
it to `perry.compilePackages` and the entire `app.fetch` surface
including middleware (`hono/logger`, `hono/cors`, `hono/jwt`), route
groups, and JSON responses works unchanged (issues #421, #486, #487
closed). `app.fetch` is enough for testing, edge-runtime deployments
(Cloudflare Workers / Vercel Edge / AWS Lambda / Deno Deploy — those
runtimes call `app.fetch` themselves), and any scenario where some
outer host hands you a `Request`.

```typescript,no-test
import { Hono } from "hono"
import { logger } from "hono/logger"

const app = new Hono()
app.use("*", logger())
app.get("/", (c) => c.json({ message: "hello", ok: true }))

// app.fetch() works end-to-end — feed it a Request, get a Response.
const res = await app.fetch(new Request("http://localhost/"))
console.log(res.status, await res.text())

export default app  // for CF Workers / similar runtimes
```

`package.json`:

```json
{
  "perry": {
    "compilePackages": ["hono"]
  }
}
```

### Long-lived HTTP server (port-listening)

The canonical "deploy a hono app as a native binary on a Linux VM"
pattern compiles and links on a stock Perry binary. A hand-rolled
`node:http` adapter that drives `app.fetch` works directly:

```typescript,no-test
import { createServer } from "node:http";

const server = createServer((req, res) => {
  const headers = new Headers();
  headers.set("content-type", "text/plain");
  const fetchReq = new Request(`http://localhost${req.url}`, { method: req.method });
  // ... await app.fetch(fetchReq), then copy status/headers/body onto `res`.
  res.end("ok");
});
server.listen(3000);
```

The `node:http` server FFIs and the Web Fetch `Headers` / `Request` /
`Response` constructors now link together (issues #589, #1652). For a
turnkey adapter, prefer [perry's Fastify binding](#fastify-server) with a
single catch-all route delegating to `app.fetch`.

### `@perryts/hono-server`

`@perryts/hono-server` (in-tree at `packages/hono-perry-server`) packages that
catch-all-over-Fastify shim as Hono's standard `serve({ fetch, port })`
contract — the Perry counterpart to `@hono/node-server` / `@hono/bun`:

```typescript,no-test
import { Hono } from "hono"
import { serve } from "@perryts/hono-server"

const app = new Hono()
app.get("/", (c) => c.json({ ok: true }))

serve({ fetch: app.fetch, port: 3000 }, (info) => {
  console.log(`listening on :${info.port}`)
})
```

It translates each Fastify request into a Web `Request`, awaits `app.fetch`,
and copies the `Response`'s status / headers / body back onto the reply.
Requires Perry ≥ 0.5.1027 (`Request.headers`, #1649). The adapter shipped
under closed issue #1654.

## Fastify Server

```typescript,no-test
{{#include ../../examples/stdlib/http/snippets.ts:fastify-server}}
```

Perry's Fastify implementation is API-compatible with the npm package. Routes, request/reply objects, params, query strings, and JSON body parsing all work.

## Fetch API

```typescript,no-test
{{#include ../../examples/stdlib/http/snippets.ts:fetch-api}}
```

`response.url` omits the fragment from the final URL, including after a
redirect. The original `request.url` and the `Location` header retain theirs.

For `blob:` and `data:` URLs, `fetch()` copies the bytes when called. Aborting
before the promise settles rejects it with `signal.reason`.

Fetch objects expose their inherited `constructor` and symbol properties.
Own properties, including an own `constructor` set to `undefined`, take
precedence over the prototype. Replacing a global constructor does not
change the constructor inherited by existing instances.

The body of a `Response`, a `Request` or a `fetch()` call sets its
`Content-Type`, unless the init names one: a `FormData` gives
`multipart/form-data` with its boundary, a `Blob` or `File` its `type`, a
`URLSearchParams` `application/x-www-form-urlencoded;charset=UTF-8`, and a
string `text/plain;charset=UTF-8`. Bytes and streams give none.

The body of a `Request` or a `Response` may be a `ReadableStream`, an async
iterable or a Node stream, including the `req` of a `node:http` server. It is
read when the body is consumed, up to its end, and an error of the stream, such
as a client that aborts, rejects that read. `fetch()` reads such a body to its
end before it sends the request.

Each call to `blob.stream()` returns a fresh `ReadableStream` of `Uint8Array`
chunks. To unpack gzip data, pass `blob.stream().pipeThrough(new DecompressionStream("gzip"))`
to `new Response(stream)` and await the response’s `arrayBuffer()`.

A `ReadableStream` subclass can serve as the source or readable output of
`pipeThrough()` and as the body of a `Response`. If you omit the constructor,
the subclass forwards the source and queuing strategy to `ReadableStream`.
An object created with `Object.create(ReadableStream.prototype)` has no stream
state and cannot be piped.

You can pass a `WritableStream` subclass instance directly to
`new ReadableStream(source).pipeTo(sink)`. To keep the sink open for another
pipe, pass `{ preventClose: true }` and await the first pipe before reusing it.

With `pipeThrough({ readable, writable })`, the returned stream is the supplied
`readable`. If both the source and that independent readable already have data,
a fresh sink with synchronous startup receives the first write before an
immediate `await reader.read()` resumes.

`Headers` and `FormData` are iterable and can be passed to
`Object.fromEntries`, which respects an own `Symbol.iterator` override.
Their default `[Symbol.iterator]()` methods return iterators whose `next()`
yields one `[name, value]` pair at a time.
Symbol presence checks (`Symbol.iterator in headers`) do not invoke property getters.

## Axios

```typescript,no-test
{{#include ../../examples/stdlib/http/snippets.ts:axios-client}}
```

## WebSocket

```typescript,no-test
{{#include ../../examples/stdlib/http/snippets.ts:websocket-client}}
```

`ws` has no native binding: `import { WebSocket, WebSocketServer } from "ws"`
compiles the real npm package from source (install it with `npm install ws`),
so its framing, `permessage-deflate`, close handshake and the
`WebSocketServer` modes (`{ port }`, `{ server }`, `{ noServer: true }` with
`handleUpgrade`) are the package's own code running over Perry's `node:http`
and `node:net`.

The global `WebSocket` (no import) is the WHATWG client Node exposes, with
its connection served by `perry-ext-ws`: an `EventTarget` that fires `open`,
`message` (a `MessageEvent`), `error` and `close` (a `CloseEvent`) to both
`on*` handlers and `addEventListener` listeners, with `url`, `protocol`,
`extensions`, `readyState`, `bufferedAmount` (payload bytes not yet written),
`binaryType` (binary messages arrive as a `Blob`, or as an `ArrayBuffer` after
`binaryType = "arraybuffer"`), `send()` and `close(code, reason)`. The
`ws`-style `.on()` / `.ping()` / `.terminate()` methods belong to the npm
package's `WebSocket`, not to the global.

## AWS S3 / S3-Compatible Object Storage

[`@bradenmacdonald/s3-lite-client`](https://github.com/bradenmacdonald/s3-lite-client) is a zero-dependency, MIT-licensed S3 client (~1.9k LoC, derived from the official MinIO JS client without the lodash/async/xml2js baggage). It compiles natively under `perry.compilePackages` with no patches required — verified against a SigV4 presigned-URL byte-for-byte match with `bun` (issue #551).

```json
{
  "perry": {
    "compilePackages": ["@bradenmacdonald/s3-lite-client"]
  }
}
```

```typescript,no-test
import { S3Client } from "@bradenmacdonald/s3-lite-client"

const s3 = new S3Client({
    endPoint: "https://s3.us-east-1.amazonaws.com",
    region: "us-east-1",
    bucket: "my-bucket",
    accessKey: process.env.AWS_ACCESS_KEY_ID,
    secretKey: process.env.AWS_SECRET_ACCESS_KEY,
})

// Presigned GET URL (no network I/O — pure SigV4 signing)
const url = await s3.presignedGetObject("path/to/object.png", { expirySeconds: 3600 })
console.log(url)

// Upload bytes
await s3.putObject("path/to/object.txt", "hello world", {
    metadata: { "x-amz-acl": "public-read" },
})

// Stream a download — returns a standard fetch Response
const res = await s3.getObject("path/to/object.txt")
console.log(await res.text())

// Head / Delete / List
const meta = await s3.statObject("path/to/object.txt")
console.log(meta.size, meta.lastModified)

for await (const obj of s3.listObjects({ prefix: "path/to/" })) {
    console.log(obj.key, obj.size)
}

await s3.deleteObject("path/to/object.txt")
```

Same code works against any S3-compatible service — only `endPoint` changes:

| Service | `endPoint` |
|---------|-----------|
| AWS S3 | `https://s3.<region>.amazonaws.com` |
| Cloudflare R2 | `https://<account>.r2.cloudflarestorage.com` |
| MinIO | `http://localhost:9000` |
| Backblaze B2 | `https://s3.<region>.backblazeb2.com` |
| DigitalOcean Spaces | `https://<region>.digitaloceanspaces.com` |
| Supabase Storage | `https://<project>.supabase.co/storage/v1/s3` |
| LocalStack (testing) | `http://localhost:4566` |

The full SigV4 signing chain (Web Crypto HMAC-SHA-256 + SHA-256, TextEncoder, URLSearchParams, Headers iteration, typed-array byte marshalling) is exercised end-to-end. Read paths (`getObject`, `statObject`, `deleteObject`, `listObjects`, `presignedGetObject`, `presignedPostObject`) are verified byte-identical to `bun` against pinned test vectors and will authenticate against real S3.

Multipart uploads (`putObject` with a `ReadableStream` source large enough to chunk) exercise additional surface — `WritableStream` / `TransformStream` subclassing per #562 — that path compiles but isn't independently verified against pinned vectors here.

For the AWS SDK v3 (`@aws-sdk/client-s3`): Perry currently can't compile it. Its dependency tree pulls in `@smithy/*` and runtime middleware registration that uses `Proxy` and dynamic property assignment, neither of which is in Perry's [TypeScript subset](../language/limitations.md). `@bradenmacdonald/s3-lite-client` covers the same surface (Put/Get/Head/Delete/List/presign + multipart) for almost every real-world need.

## Next Steps

- [Databases](database.md)
- [Overview](overview.md) — All stdlib modules
