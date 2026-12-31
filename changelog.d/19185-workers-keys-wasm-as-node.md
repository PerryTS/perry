Six results of the Node modules and WebAssembly are Node's:

- **Workers and Node-API addons:** a Worker that ends, also by `terminate()`, waits for the running async work of its addons and calls each `complete` callback.
- **Byte objects:** a named property of a `Buffer`, typed array, `ArrayBuffer` or `DataView` can have any text as its name, and `Object.keys` and `JSON.stringify` list it.
- **WebAssembly:** exported functions and `WebAssembly.Global` take and return `externref` values, an `externref` table shows JavaScript what wasm stored, and an import with several results takes them from the returned iterable (#17167).
- **Encrypted keys:** the scrypt, PBKDF2 and PKCS#12 numbers of a key, also in `key` and `pfx` of a TLS context, have OpenSSL's limits and Node's errors.
- **Signatures:** `crypto.sign` and `crypto.verify` use the `context` of an Ed25519 key and `crypto.subtle` that of Ed448; a key type without one refuses it. A signature that an earlier Perry made with such a context has to be made again.
- **`node:http`:** an answer of a `checkContinue` listener without `writeContinue()` closes the connection, however it is made.
