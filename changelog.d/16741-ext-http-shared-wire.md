- **One HTTP response encoder.** `perry-ext-http` encoded its response head with
  a copy of `perry-http-server`'s wire module and now uses that module directly.
  The precomputed status lines for common codes moved with it, so the other
  servers built on `perry-http-server` skip the per-response `format!` too.
