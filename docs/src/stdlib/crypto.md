# Cryptography

Perry natively implements password hashing, JWT tokens, and Ethereum cryptography.

## bcrypt

```typescript
{{#include ../../examples/stdlib/crypto/snippets.ts:bcrypt}}
```

## Argon2

```typescript
{{#include ../../examples/stdlib/crypto/snippets.ts:argon2}}
```

## JSON Web Tokens

```typescript
{{#include ../../examples/stdlib/crypto/snippets.ts:jwt}}
```

## Node.js Crypto

```typescript
{{#include ../../examples/stdlib/crypto/snippets.ts:crypto-node}}
```

The `node:crypto` default export inherits from `Object.prototype`. Its
`webcrypto` object inherits the `subtle` getter and the `getRandomValues` and
`randomUUID` methods from `Crypto.prototype`, so `"subtle" in webcrypto`
works without calling the getter.

### Argon2 parameters

`crypto.argon2Sync` and callback-based `crypto.argon2` include optional `secret`
(pepper) and `associatedData` in the derived key. Both accept strings, Buffers,
ArrayBuffers, TypedArrays, and DataViews; views use only their visible bytes.
Omitted, `undefined`, and empty inputs are equivalent. Async calls copy the
inputs before submission, so later mutations do not change the key.

**Compatibility limit:** Perry currently supports at most 32 bytes of
`associatedData`, imposed by its Argon2 dependency. Longer inputs throw
`RangeError` with code `ERR_OUT_OF_RANGE` synchronously, including for
`crypto.argon2`; Node supports longer inputs.

### Elliptic curves

`generateKeyPair`, `generateKeyPairSync`, `createECDH`, `sign`, `verify`, and
the PEM, DER and JWK forms of a key accept `P-256`, `P-384`, `P-521` and
`secp256k1`, the curves `getCurves()` lists. For `secp256k1`, `verify` accepts
both valid `s` values of a signature, as Node does.

`createDiffieHellman`, `generateKeyPair` and `KeyObject.export` check their
arguments and options, and throw Node's errors for invalid ones.

**Compatibility limits:** `paramEncoding: "explicit"` is accepted, but the
exported key still names its curve instead of carrying its parameters.

### Diffie-Hellman

`getDiffieHellman(name)` serves the groups `modp1`, `modp2`, `modp5` and
`modp14` to `modp18`, and throws `ERR_CRYPTO_UNKNOWN_DH_GROUP` for any other
name. `createDiffieHellman(size)` generates a new safe prime of `size` bits,
from 512 to 10000, on the calling thread. As in Node, that takes seconds from
1536 bits up, so prefer a named group. A size that cannot be served throws;
no smaller group replaces it.

`verifyError` reports what OpenSSL finds wrong with the prime and the
generator. `diffieHellman({ privateKey, publicKey }[, callback])` takes X25519
keys and EC keys on the same curve.

**Compatibility limits:** `diffieHellman` does not take X448 or `dh` keys. On
WASI, primes come from a slower pure Rust search.

### Private keys in PEM text

`crypto.createPrivateKey`, and every call that takes a private key, reads the
first private key of a text. Certificates, parameters and other text can stand
before and after it. The base64 lines can have any length; after an empty line
in the block they must have 64 characters, as in Node. A text without a private
key throws `ERR_OSSL_UNSUPPORTED`.

**Compatibility limits:** DSA, DH, Ed448, X448 and SLH-DSA keys, RSA keys with
more than two primes, and EC keys on curves other than P-256, P-384, P-521 and
secp256k1 or with explicit parameters can be imported and exported as `pkcs8`,
but not used: every other call throws `The key type is not supported`. Their
`asymmetricKeyDetails` is empty. Keys encrypted with `Proc-Type` and `DEK-Info`
are not read.

### Ed25519 and X25519 JWK keys

`crypto.createPrivateKey` and `crypto.createPublicKey` import an OKP JWK
(`{ key: jwk, format: "jwk" }`) whose `crv` is `Ed25519` or `X25519`. A private
key needs `d` and `x`, which must belong together; a public key needs `x`, and a
private JWK also gives its public key. A malformed JWK throws `TypeError` with
code `ERR_CRYPTO_INVALID_JWK`.

**Compatibility limits:** `Ed448` and `X448` keys are not supported. An Ed25519
public JWK whose `x` is not a point on the curve throws at import; Node imports
it and the key fails when it is used.

### Digest streams

Hash and Hmac instances inherit stream methods such as `write`, `on`, and
`pipe` through `LazyTransform` and `Transform`. Both prototypes expose
`_transform` and `_flush`. Calling `end()` makes the digest available to
`read()` as a Buffer.

## Ethers

`ethers` has no native binding: `import { ethers } from "ethers"` compiles the
real npm package (and `@noble/curves` / `@noble/hashes`) from source. Address,
unit and hashing helpers and wallet creation match Node; ABI decoding (#13960)
and transaction / message signing (#13961) do not work yet.

```typescript
{{#include ../../examples/stdlib/crypto/snippets.ts:ethers}}
```

## Next Steps

- [Utilities](utilities.md)
- [Overview](overview.md) — All stdlib modules
