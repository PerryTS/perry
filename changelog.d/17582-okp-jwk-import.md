- **`createPrivateKey` and `createPublicKey` import Ed25519 and X25519 JWKs.**
  A `kty: "OKP"` JWK with `format: "jwk"` becomes a KeyObject, and the same
  JWK works as a `{ key, format: "jwk" }` argument to `sign` and `verify`. A
  malformed one (wrong length, missing `x`, a `d` that does not match `x`, an
  unknown curve) throws `ERR_CRYPTO_INVALID_JWK` as in Node, instead of
  `ERR_INVALID_ARG_TYPE` for every OKP JWK (#17156).
