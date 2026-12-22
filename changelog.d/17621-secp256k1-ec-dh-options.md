- **`node:crypto` supports `secp256k1`.** `getCurves()` listed it, but nothing
  accepted it. It now works in `generateKeyPair`, `createECDH`, `sign` and
  `verify`, and in the PEM, DER and JWK forms of a key.
- **EC and DH options are checked.** `generateKeyPair` and `KeyObject.export`
  validate `format`, `type` and `paramEncoding`, and `createDiffieHellman`
  validates its prime, generator and encodings, with Node's errors.
- **DER keys import** through `createPrivateKey` and `createPublicKey`, and
  `KeyObject.from` keeps the curve of P-384 and P-521 keys.
