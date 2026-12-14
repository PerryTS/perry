- **`process.stdin` `once` and `prependListener`.** A `once("data", …)` stdin
  listener fired on every chunk instead of the first one, and
  `process.stdin.prependListener` / `prependOnceListener` were missing. Each
  stdin event now keeps one ordered listener list, so `once` listeners fire
  once and prepended listeners run first, in the same order as Node.
