### Fixed
- `fs.promises.glob`: the error a search ends with (an invalid pattern or option, or a throw from the program's `exclude` function) stays valid until the iterator's first `next()` rejects with it. A collection in between could free it.
