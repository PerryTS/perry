- **A TLS peer certificate has Node's fields and its real issuer.**
  `getPeerCertificate()` and the certificate `checkServerIdentity` receives gain
  `fingerprint256` and the rest of Node's fields, and `issuerCertificate` is the
  issuer, not the certificate itself. The issuer's key must have made the
  signature: another certificate with the same name is not shown.
  `X509Certificate.toLegacyObject()` builds the same object. `http2.connect` with
  `ca: []` no longer trusts the default roots. A certificate with text that is
  not ASCII is read as OpenSSL does, and a CA name matches in any encoding.
  Of an expired root and its renewal, the valid one is the issuer. A directory
  name in `subjectaltname`, and every attribute OpenSSL names, reads as in Node.
