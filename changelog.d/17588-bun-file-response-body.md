- **`new Response(Bun.file(path))` sends the file.** A `Bun.file(...)` used as
  a `Response` body was coerced with ToString, so `Bun.serve` static-file
  handlers answered `[object Object]`. The body is now the file's bytes, with
  the `Content-Type` Bun gives its extension. When the file is missing or
  unreadable, reading the body rejects with the read's `ENOENT`-style error, as
  in Bun: `text()` / `json()` / `arrayBuffer()` / `bytes()` reject, and
  `Bun.serve` passes the error to its `error` handler or answers 500 without one.
