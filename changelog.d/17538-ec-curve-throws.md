- **An unsupported EC curve throws instead of becoming P-256.**
  `generateKeyPairSync("ec")`, `generateKeyPair("ec")` and its promisified
  form throw Node's `TypeError [ERR_CRYPTO_INVALID_CURVE]: Invalid EC curve
  name` for a `namedCurve` Perry does not implement (including `secp256k1`
  and the spellings OpenSSL rejects, such as `secp256r1` and `p-256`), and
  `ERR_INVALID_ARG_TYPE` for a non-string one, where they generated a P-256
  key. JWK encodings of a P-384 or P-521 pair were P-256 keys too; they now
  name the requested curve, and `createPublicKey`, `createPrivateKey` and
  `KeyObject.export` read and write those JWKs.
- **`createECDH` and `ECDH.convertKey` support `prime256v1`, `secp384r1` and
  `secp521r1`.** Any other curve name, `secp256k1` included, throws
  `ERR_CRYPTO_INVALID_CURVE` instead of returning `undefined`, as
  `createECDH` always did when called as a value; names are case-sensitive.
  An empty key still converts to `""` whatever the name, as in Node.
  `getPrivateKey` omits leading zero bytes as Node does, and `setPrivateKey`
  accepts a key of any length. An invalid key, point, format or encoding
  throws Node's error instead of returning `undefined` or being ignored,
  including a format or output encoding that is not a string. `setPrivateKey`
  and `setPublicKey` return the object, `setPublicKey` takes effect, and the
  `hybrid` format and every string encoding work (#17011).
- **`latin1`, `binary`, `ascii` and `utf16le` crypto input is read by UTF-16
  code unit.** ECDH keys, `createSecretKey`, `cipher.update`, `mac.update` and
  `verify` signatures decode characters outside the BMP and lone surrogates as
  `Buffer.from` does in Node. An encoding passed beside bytes is ignored by
  `createSecretKey` and `cipher.update`.
