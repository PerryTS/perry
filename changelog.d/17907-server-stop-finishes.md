- **`Bun.serve`'s `server.stop()` lets running answers finish.** It cut off an
  answer that was still being sent, and its promise resolved at once. It now
  closes each connection after its last byte and resolves when all are closed;
  `stop(true)` still closes at once.
