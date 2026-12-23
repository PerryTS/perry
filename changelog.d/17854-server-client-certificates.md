- **`https` and `http2` servers check client certificates.** `requestCert`,
  `rejectUnauthorized` and `ca` were ignored by `https.createServer` and
  `http2.createSecureServer`, and `request.socket.authorized` was always `true`
  on `https`. Both now ask for the certificate, refuse with `'tlsClientError'`
  the clients that Node refuses, and report `authorized` and
  `authorizationError`. `minVersion`, `maxVersion`, `secureProtocol`,
  `setSecureContext` and
  `addContext` work on both, with `*` anywhere in a name and a certificate of
  each key type; a context with only `ca` leaves the server's in charge; options
  that Node ignores because they are inherited are ignored too; `crl` and `SNICallback` throw with `requestCert`. Options with
  getters survive a collection. A failed handshake no longer ends the process of
  an `http2` server. A `tls.SecureContext` no longer shows its `key`.
