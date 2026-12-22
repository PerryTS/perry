- **`createDiffieHellman(size)` and `getDiffieHellman(name)` use the size and
  the group asked for.** Both always used one 1024-bit prime. Sizes from 512 to
  10000 bits get a new safe prime, `modp1` to `modp18` are Node's groups, and
  anything else throws. Keys and secrets agreed with a larger size or group
  name before this release had 1024-bit strength.
- **`crypto.diffieHellman` supports EC keys** and its callback, and throws
  Node's errors for keys that do not match.
- **`DiffieHellman` methods** report `verifyError` and throw Node's errors for
  unknown encodings, missing keys and invalid peer keys.
- **`checkPrime`** rejects composites built to pass a fixed set of bases.
