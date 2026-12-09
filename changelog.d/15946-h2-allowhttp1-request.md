- **`http2.createSecureServer({ allowHTTP1: true })` serves HTTP/1.1.** An
  HTTP/1.1 connection was reset when the program had no HTTP/1.1 server of
  its own, because the handoff stored a route whose sink nothing had
  registered. A client that offers no ALPN (Node's `https.request` default)
  was refused instead of served as HTTP/1.1. A request that did get through
  never emitted `'data'` or `'end'`. All three now match Node. The body
  reaches the request before any `process.nextTick` or microtask scheduled by
  the handler or a `'request'` listener runs, and `server.close()` no longer
  destroys a handed-off HTTP/1.1 connection with a response in flight.

- **`http` upgrade listeners on the server object.** An upgrade request on a
  server whose listeners live on its JavaScript object went to the
  `'request'` handler, because the upgrade check read only the native
  listener lists. It now asks the server's `listenerCount('upgrade')`, and the
  `'upgrade'` listeners receive it as in Node (#10471).

- **`https.createServer` request bodies.** The request never emitted `'data'`
  or `'end'`, so a handler that answered from `req.on('end')` never answered
  and the client waited forever. The HTTPS dispatch now pushes the body and
  its end into `req` after the handler and every `'request'` listener run,
  before any `process.nextTick` or microtask any of them scheduled.

- **HTTPS half-close.** A client that sent its request and then ended its side
  of the TLS connection (`socket.end(request)`) got no response, even from a
  handler that answered at once. The peer's EOF arrived with the request and
  aborted it before the handler ran. The EOF now waits until the queued
  request has been dispatched, as in Node.
