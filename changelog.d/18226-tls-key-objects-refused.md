`key`, `cert`, `ca`, `crl`, `pfx` and `passphrase` of `node:tls`, `node:https` and `node:http2` refuse a `KeyObject` or `CryptoKey`, as in Node; `key.export(...)` gives the text that they accept.
