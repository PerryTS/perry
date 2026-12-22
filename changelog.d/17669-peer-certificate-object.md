- **A TLS peer certificate has Node's fields and its real issuer.**
  `getPeerCertificate()` and the certificate `checkServerIdentity` receives gain
  `fingerprint256` and the rest of Node's fields, and `issuerCertificate` is the
  issuer, not the certificate itself. `X509Certificate.toLegacyObject()` builds
  the same object. `http2.connect` with `ca: []` no longer trusts the default
  roots, and a certificate with text that is not ASCII is read as OpenSSL does.
