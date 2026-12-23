### Fixed

- `throw()` on an async generator that `return()` finished inside a `try` rejects; it ran the `catch` block of the finished body.
