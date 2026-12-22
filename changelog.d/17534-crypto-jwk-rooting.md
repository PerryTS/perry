- **RSA and P-256 JWKs keep every member across a collection.**
  `KeyObject.export({ format: "jwk" })` and `generateKeyPairSync` with a `jwk`
  encoding build the JWK with the object rooted, so a garbage collection while
  its members are written no longer leaves them on a moved object's old copy
  (#17157).
