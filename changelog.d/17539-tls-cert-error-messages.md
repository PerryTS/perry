- **`tls.connect` certificate failures say what Node says.** A self-signed
  server certificate now fails with `err.message` `self-signed certificate`
  instead of rustls's `invalid peer certificate: Other(OtherError(CaUsedAsEndEntity))`,
  and a host name the certificate does not cover gets Node's
  `checkServerIdentity` reason (`Host: example.com. is not in the cert's
  altnames: DNS:localhost, IP Address:127.0.0.1`, or `IP: 10.0.0.9 is not in
  the cert's list: 127.0.0.1`) instead of rustls's name list. `err.code` was
  already Node's. Node's `--use-system-ca` hint is not copied (#15314).
- **`socket.authorizationError` names the real cause.** With
  `rejectUnauthorized: false`, a `tls.connect` or HTTPS client socket verifies
  the peer's chain after the handshake, as Node does: `authorized` is `true`
  for a chain that reaches a trusted root (before, only when the leaf itself
  was listed in `ca`), and `authorizationError` is OpenSSL's cause
  (`UNABLE_TO_VERIFY_LEAF_SIGNATURE`, `SELF_SIGNED_CERT_IN_CHAIN`,
  `UNABLE_TO_GET_ISSUER_CERT_LOCALLY`, `CERT_HAS_EXPIRED`, …) instead of
  always `DEPTH_ZERO_SELF_SIGNED_CERT` (#15314).
