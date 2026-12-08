- **`http2.createSecureServer({ allowHTTP1: true })` serves HTTP/1.1.** An
  HTTP/1.1 connection was reset when the program had no HTTP/1.1 server of
  its own, because the handoff stored a route whose sink nothing had
  registered. A client that offers no ALPN (Node's `https.request` default)
  was refused instead of served as HTTP/1.1. A request that did get through
  never emitted `'data'` or `'end'`. All three now match Node. The body
  reaches the request before any `process.nextTick` or microtask scheduled by
  the handler or a `'request'` listener runs, and `server.close()` no longer
  destroys a handed-off HTTP/1.1 connection with a response in flight.
