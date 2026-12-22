- **Exported JWKs keep every member across a collection.**
  `KeyObject.export({ format: "jwk" })`, `generateKeyPairSync` with a `jwk`
  encoding and `crypto.subtle.exportKey("jwk", …)` build the JWK with the object
  rooted, so a garbage collection while its members are written no longer leaves
  them on a moved object's old copy. The results of `crypto.getCipherInfo`,
  `getHashes`, `getCiphers`, `getCurves`, `secureHeapUsed` and `encapsulate`, and
  the error of a failed `decipher.final()`, are built the same way (#17157).
