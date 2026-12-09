- **`net.connect` writes during a custom `lookup`.** A `write()` or `end()`
  made while `options.lookup` had not answered destroyed the socket with
  `write ENOENT`. The connect now holds them for the connection the answer
  opens, as it does while the runtime resolves a hostname, and a destroy or
  a failed lookup fails their callbacks.
