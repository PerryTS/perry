- **`tls.connect`, HTTPS and `http2.connect` certificate failures say what Node
  says.** A self-signed
  server certificate now fails with `err.message` `self-signed certificate`
  instead of rustls's `invalid peer certificate: Other(OtherError(CaUsedAsEndEntity))`,
  and a host name the certificate does not cover gets Node's
  `checkServerIdentity` reason (`Host: example.com. is not in the cert's
  altnames: DNS:localhost, IP Address:127.0.0.1`, or `IP: 10.0.0.9 is not in
  the cert's list: 127.0.0.1`) instead of rustls's name list. `err.code` was
  already Node's. Node's `--use-system-ca` hint is not copied (#15314).
  A certificate that `ca` lists itself but whose name does not match now fails
  an HTTPS request with that same reason, not `ERR_SSL_PROTOCOL_ERROR`.
- **`socket.authorized` and `authorizationError` say what a rejecting client
  would.** With `rejectUnauthorized: false`, a `tls.connect` or HTTPS client
  socket runs that client's verifier after the handshake, with the same roots,
  host name and `checkServerIdentity` callback: `authorized` is `true` for a
  chain that reaches a trusted root (before, only when the leaf itself was
  listed in `ca`, and then even if it had expired or named another host), and
  `authorizationError` is OpenSSL's cause (`UNABLE_TO_VERIFY_LEAF_SIGNATURE`,
  `SELF_SIGNED_CERT_IN_CHAIN`, `UNABLE_TO_GET_ISSUER_CERT_LOCALLY`,
  `CERT_HAS_EXPIRED`, …) instead of always `DEPTH_ZERO_SELF_SIGNED_CERT`
  (#15314). Two issuers with one name are told apart by their key identifiers,
  and a refusal that is not about the issuer keeps its own cause
  (`INVALID_PURPOSE`, `CERT_SIGNATURE_FAILURE`, `PATH_LENGTH_EXCEEDED`).
- **An HTTPS request's `checkServerIdentity` judges the peer's certificate.** It
  ran before the connection opened, with an empty certificate object, so a
  callback that refused the real certificate let the request through. As in
  Node, it now runs once per handshake, with the certificate, when the chain
  verified and before the request leaves; on `tls.connect` too, `authorized`
  stays `false` until it accepts. An `https.Agent` whose callback refused a
  server asks it again for the next connection, and a request with its own
  callback never takes a pooled connection. A garbage collection that moves the
  callback no longer costs its Agent the pooled connection and the TLS session.
- **A pooled HTTPS connection keeps its `authorized`** when a second request
  with `rejectUnauthorized: false` reuses it.
- **`rejectUnauthorized: false` still requires the server to hold its
  certificate's key**, as Node does. The client accepted the handshake
  signature unchecked, so a peer could present someone else's certificate.
  P-521 and Ed448 keys, which Perry cannot check, still connect, as in Node, but
  without that proof: they are never `authorized`, where Node authorizes a
  trusted one.
- **`tls.connect` without `ca` reads the system's root certificates once per
  process**, as Node does, not on every connection (about 90 ms each on macOS).
