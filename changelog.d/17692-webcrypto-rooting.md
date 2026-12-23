- **WebCrypto keeps the objects it holds rooted across allocations.** Key
  buffers and pair objects of `generateKey` and `encapsulateKey`, the strings of
  a `DOMException`, and the algorithm, key and usage arguments of every
  `crypto.subtle` method were read through addresses taken before a call that
  can collect. A collection in between could move or free them (#17549). A getter
  on an element of a usages or `key_ops` array that allocated made the call
  reject, and a collection while `digest` was pending could lose its promise.
