A Transform's `end()` emits `'readable'` for its end of stream before it
returns, as node's `onEofChunk` does for a readable side that is not `sync`
(#15736); a `'readable'` already queued for a chunk still follows on the next
tick. `write()` returns `false` when the write failed synchronously and left
the stream errored or destroyed. The stream state getters (`readableLength`,
`writable`, `readableEnded`, ...) build a LazyTransform's (crypto Hash, Hmac,
Mac, Cipheriv) state on first read instead of answering `undefined`.
