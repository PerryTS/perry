- **`new Response(Bun.file(path))` sends the file.** A `Bun.file(...)` used as
  a `Response` body was coerced with ToString, so `Bun.serve` static-file
  handlers answered `[object Object]`. The body is now the file's bytes, with
  the `Content-Type` Bun gives its extension. When the file is missing or
  unreadable, reading the body rejects with the read's `ENOENT`-style error, as
  in Bun: `text()` / `json()` / `arrayBuffer()` / `bytes()` reject, and
  `Bun.serve` passes the error to its `error` handler or answers 500 without one.
  The failure also survives reading `response.body`, a clone and a re-wrap.
- **Only a real `Bun.file()` names a file.** `Bun.write`, `Bun.hash`, the stdio
  of `spawn` and fetch bodies recognised a BunFile by a plain property, so an
  object from `JSON.parse` could make them read or write any path. The property
  now holds a value that program data cannot build.
- **`new Response(body, init)` keeps its body when `init` builds another
  `Response` or `Request`.** The inner constructor used to consume the outer
  binary or streamed body and its content type.
