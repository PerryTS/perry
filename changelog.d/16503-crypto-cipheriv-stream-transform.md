`crypto.Cipheriv` and `crypto.Decipheriv` are now streams, as node's are
(`LazyTransform`, following #4138 for Hash/Hmac; #2479): `pipe()`, `write()`,
`end()`, `on('data')`, `read()` and `stream.pipeline()` drive `update()` /
`final()`. `getAuthTag()` answers after the stream finishes, `setAuthTag()`
before `end()` is honoured, and a failed GCM authentication or a bad padding is
an `error` event that rejects `pipeline()`. They used to have no stream
methods at all, so `pipeline(src, cipher, dst)` never settled.
`update()` and each stream write now emit what OpenSSL emits: CBC/ECB every
whole block (decryption holds the last one back for unpadding) instead of
everything at `final()`, and GCM / ChaCha20-Poly1305 encryption keeps a
running GHASH / Poly1305 instead of re-encrypting all earlier input on every
call. Key wrap and AEAD decryption still emit at `final()`, so GCM plaintext
is released only after the tag authenticates.
