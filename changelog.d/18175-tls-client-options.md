TLS clients accept and refuse what Node does in five more cases:

- `tls.connect` and `http2.connect` skip the certificate check only for `rejectUnauthorized: false`, not for `0`, `""` or `null`.
- `fetch` and `WebSocket` trust what `tls.setDefaultCACertificates()` sets.
- `http2.connect` calls `checkServerIdentity` before any request leaves.
- With `rejectUnauthorized: false` a server with a P-521 key must prove that it holds it, and one with an Ed448 key is refused.
- The other certificates of a `pfx` are trusted beside `ca`, and a key encrypted with PBKDF2 and HMAC-SHA1 opens.
