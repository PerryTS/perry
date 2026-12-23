- **`tls` servers check client certificates as `https` and `http2` do.**
  `tls.createServer` had its own check, which trusted other certificates than
  Node, gave other error codes and did not judge by the `ca` of the context that
  the client's server name selects. It now uses the check of `https` and
  `http2`. With `requestCert`, `crl`, `SNICallback` and `ALPNCallback` throw,
  because ignoring them would let in clients that Node refuses.
  `socket.setKeyCert()` and the answer of `SNICallback` count for one connection,
  and `setKeyCert()` throws without a certificate and its key.
- **A `tls.connect` client no longer hangs when its peer ends the connection
  during the handshake.** It got `'end'` and stayed open. It now gets
  `ECONNRESET` "Client network socket disconnected before secure TLS connection
  was established" and `'close'`, as in Node. `https` requests report the same
  message instead of "socket hang up".
