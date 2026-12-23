- **`Readable.toWeb()` and `Duplex.toWeb()` wait for a source whose data comes
  later.** An empty buffer was taken as the end, so a request body that arrives
  in parts, a socket, a transform or an http client response was cut short
  without an error. A source that is destroyed before its end now rejects the
  reader, and `cancel(reason)` no longer raises an unhandled `'error'`, as in Node.
