- **An unsupported EC curve throws instead of becoming P-256.**
  `generateKeyPairSync("ec")`, `generateKeyPair("ec")` and its promisified
  form throw Node's `TypeError [ERR_CRYPTO_INVALID_CURVE]: Invalid EC curve
  name` for a `namedCurve` Perry does not implement (including `secp256k1`
  and the spellings OpenSSL rejects, such as `secp256r1` and `p-256`), and
  `ERR_INVALID_ARG_TYPE` for a non-string one, where they generated a P-256
  key. `createECDH` supports `secp384r1` and `secp521r1`, and throws the same
  error for any other name instead of returning `undefined` (#17011).
