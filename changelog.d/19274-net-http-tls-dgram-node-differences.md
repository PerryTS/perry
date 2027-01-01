- **`net`, `tls`, `http`, `http2` and `dgram` fail, listen and connect as Node.**
  A request or an http2 session to a name whose addresses all fail gives the
  `AggregateError` of `net`, with one error for each address.
  `tls.connect({ path })` and `tls.connect(path)` connect to a Unix socket or a
  named pipe. `net.Server.listen({ fd })` listens on a bound socket of the
  program on Unix, and is an `'error'` event with `EINVAL` on Windows. A `dgram`
  socket emits `'listening'`, `'connect'` and `'close'` on a later tick than the
  call.
