`fs.createWriteStream(path, { mode })` creates the file with that mode
(together with `flags`, e.g. `{ flags: "wx", mode: 0o600 }`); the mode used
to be ignored. An open error from such a stream (`EEXIST` for `"wx"` on an
existing file) now rejects `await pipeline(source, ws)` and reaches the
`pipeline()` callback instead of escaping as an uncaught exception. An
`fs.WriteStream` also gains `removeListener`, `off` and `listenerCount`, and
destroying it a second time is a no-op, as in node.
