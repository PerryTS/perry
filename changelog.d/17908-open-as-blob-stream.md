- **The stream of an `fs.openAsBlob()` blob is a real web stream.** It was a
  plain object without `pipeTo()`, `pipeThrough()`, `tee()` or a BYOB reader,
  and gave the whole file as one chunk; it now reads 64 KB at a time, as in
  Node. The blob itself prints as `[object Blob]`.
