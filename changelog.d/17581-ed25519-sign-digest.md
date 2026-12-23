- **`crypto.sign` and `crypto.verify` refuse a digest with an Ed25519 key.**
  Ed25519 signs the message itself, so a named digest throws as in Node:
  `ERR_OSSL_INVALID_DIGEST` for a digest OpenSSL knows (delivered to the
  callback in the callback form) and `ERR_CRYPTO_INVALID_DIGEST` for any other
  name, instead of returning a signature. `null` or `undefined` still signs
  (#17156).
