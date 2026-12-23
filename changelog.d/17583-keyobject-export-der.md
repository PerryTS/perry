- **`KeyObject.export({ format: "der" })` returns a Buffer.** An asymmetric
  KeyObject exports its DER in the encoding `type` names (`pkcs8`, `pkcs1` or
  `sec1` for a private key, `spki` or `pkcs1` for a public one, an encrypted
  PKCS#8 with `cipher` and `passphrase`), instead of returning the PEM text.
  A missing or wrong `type` and a `type` the key cannot take throw Node's
  `ERR_INVALID_ARG_VALUE` / `ERR_CRYPTO_INCOMPATIBLE_KEY_OPTIONS` (#17156).
