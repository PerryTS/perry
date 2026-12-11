- **wasm32 (and any allocator-backed region): live objects swept as marked.**
  A region extent taken from the global allocator could start with stale
  bytes where its mark bits, mark-start offset and facts live; every mapped
  backend gets them zeroed. Stale marks made a grown array look already
  marked at the next full collection, so its elements were never traced and
  were reclaimed while live. The fallback now clears that metadata.
