`crypto.Hash`, `Hmac` and `Mac` streams have a readable side (#15736). They are
node's `LazyTransform` streams, so `read()`, `'readable'`, `readableLength` and
`setEncoding()` work, and `end()` pushes the digest before it returns, as
node's `_flush` does. Before this, the digest reached `'data'` listeners only
on the next tick and `'readable'` never fired. As in node, a `Hash`'s
`digest()` after `end()` returns the digest once, its `end()` after `digest()`
still emits it, a write after `digest()` is an `ERR_CRYPTO_HASH_UPDATE_FAILED`
`'error'` event, and `destroy()` keeps the digest state; an `Hmac` finalized by
either side yields an empty digest to the other.
