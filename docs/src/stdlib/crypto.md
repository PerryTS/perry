# Cryptography

`node:crypto` and `crypto.subtle` work without a package. For passwords, Perry has its own
versions of `bcrypt` and `argon2`: import them by those names. `jsonwebtoken` and `ethers` are compiled
from npm.

```typescript
{{#include ../../examples/stdlib/crypto/snippets.ts:crypto-node}}
```

## Passwords

```typescript
{{#include ../../examples/stdlib/crypto/snippets.ts:argon2}}
```

```typescript
{{#include ../../examples/stdlib/crypto/snippets.ts:bcrypt}}
```

`argon2` has `hash`, `verify` and `needsRehash`, with the options, defaults and limits of the npm
package. Two things differ: `associatedData` may have 32 bytes at most, and a cost that is no whole
number is refused.

## JSON Web Tokens

Install `jsonwebtoken` from npm:

```typescript
{{#include ../../examples/stdlib/crypto/snippets.ts:jwt}}
```

## Ethereum {#ethers}

Install `ethers` from npm:

```typescript
{{#include ../../examples/stdlib/crypto/snippets.ts:ethers}}
```

## What does not work in `node:crypto` {#limits}

| Subject | Limit |
|---|---|
| Ciphers | AES in CBC, CCM, CFB, CTR, ECB, GCM, OFB and key-wrap mode, `chacha20-poly1305` and `des-ede3-cbc` work; `getCiphers()` lists the names. AES in CTS, GCM-SIV, OCB, SIV, XTS and padded or inverse key-wrap mode, the other DES modes, `chacha20`, ARIA, Camellia and SM4 do not. |
| Curves | `P-256`, `P-384`, `P-521`, `secp256k1`, Ed25519 and X25519 work. Ed448 and X448 do not. |
| Other keys | DSA, DH, Ed448, X448 and SLH-DSA keys, RSA keys with more than two primes, and EC keys on other curves can be read and written as `pkcs8`, but every other use throws. |
| Encrypted keys | A private key can be encrypted with AES-128, AES-192 or AES-256 in CBC mode, or with `des-ede3-cbc`. Another cipher throws `ERR_CRYPTO_UNKNOWN_CIPHER`. |
| `paramEncoding: "explicit"` | Accepted, but the key still names its curve. |
| Ed25519 JWK | A public key that is no point of the curve is refused when you import it; Node.js refuses it when you use it. |
| `crypto.argon2` | `associatedData` may have 32 bytes at most. |
| `diffieHellman` | Takes X25519 and EC keys, no X448 or `dh` keys. |
| `createDiffieHellman(size)` | Looks for a new prime on the calling thread, which takes seconds for large sizes, as in Node.js. Use a named group with `getDiffieHellman`. On WASI it is slower still. |

For certificates and encrypted connections, see [TLS and certificates](tls.md).
