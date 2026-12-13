`crypto.Cipheriv` and `crypto.Decipheriv` are now streams, as node's are
(`LazyTransform`, following #4138 for Hash/Hmac; #2479): `pipe()`, `write()`,
`end()`, `on('data')`, `read()` and `stream.pipeline()` drive `update()` /
`final()`. `getAuthTag()` answers after the stream finishes, `setAuthTag()`
before `end()` is honoured, and a failed GCM authentication or a bad padding is
an `error` event that rejects `pipeline()`. They used to have no stream
methods at all, so `pipeline(src, cipher, dst)` never settled.
Only AEAD encryption emits output per write: CBC/ECB, key wrap and AEAD
decryption emit everything at `end()`, as their `update()` already did, so
GCM plaintext is released only after the tag authenticates.
