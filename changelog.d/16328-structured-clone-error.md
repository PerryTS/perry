- **`structuredClone`'s host Map/Set entry list stays rooted while it grows.**
  Each push re-reads the rooted array instead of a raw pointer taken before
  the push, and both host ordinary-object checks share one ownership test.
