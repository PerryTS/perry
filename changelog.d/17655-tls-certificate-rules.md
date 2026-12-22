- **`tls.connect` and HTTPS accept and refuse server certificates as Node
  does.** A certificate with only a Common Name, a `CA:TRUE` leaf signed by a
  trusted CA and `servername: ""` now connect. An intermediate alone in `ca` and
  an issuer without `keyCertSign` are refused. Refusals carry Node's code for
  the chain, also when `checkServerIdentity` refuses too, and an Agent's TLS
  options win over the request's. A certificate or an extension that cannot be read
  is never part of an accepted chain, `*.com` covers no host, and an HTTPS
  `ca: 0` keeps the default roots.
