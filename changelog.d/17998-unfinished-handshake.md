- **TLS servers let go of clients that never finish the handshake.** An `https`
  or `http2` server kept the connection of a client that left before the
  handshake was finished, so its descriptor was never freed and `server.close()`
  never ended. Such a client is now reported with `'tlsClientError'` and closed,
  with the error code that Node gives. The servers of `https`, `http2` and `tls`
  read `handshakeTimeout` (120 seconds by default) and close a client that takes
  longer, and none keeps a record of a refused client.
