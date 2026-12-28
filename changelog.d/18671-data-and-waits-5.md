Fixes a group of faults in which a program sent wrong data, lost data or waited for ever.

- `fetch` and `new Request` with a `Bun.file` body that cannot be read fail with the read error instead of sending an empty body. The same holds for `new Blob([Bun.file()])` and for `FormData` with files (#17608).
- A `Buffer` over a resizable `ArrayBuffer` follows every `resize()` and `transfer()` (#17721).
- `fs.glob`, `fs.globSync` and `fs.promises.glob` list only the directories that the pattern names: `fs.globSync("/et*")` no longer walks the whole disk. `exclude` patterns and links to a parent behave as in Node.
- `Buffer` and `buffer.constructor` called as functions check their second argument. A function there crashed the process, and an unknown encoding was read as utf8.
- `write(cb)` and `end(cb)` of a net, TLS or HTTP socket that is destroyed at once report what Node reports: no error for data that left the socket, an error for data that did not.
- `'clientError'` hears `ERR_HTTP_REQUEST_TIMEOUT` also after the response has started (#17688).
- `readLines()` of a handle that cannot be read rejects with `EBADF`. An AES-GCM or ChaCha20-Poly1305 decipher returns the bytes of each `update()` at once (#17636, that part).
- A `Proxy` around a function is accepted as a callback by the Node modules, `JSON.parse`, `JSON.stringify` and `Array.from`, and runs its `apply` trap (#17707). `JSON.stringify` ignored such a replacer and wrote the fields that it drops. `crypto.randomBytes(n, value)` refuses a value that is no function.
- `removeHeader("Content-Length")` and `removeHeader("Transfer-Encoding")` on a response are kept, and `errored` of a client response holds its error.
- A readline interface has `closed`, `paused` and `cursor`. In a terminal, `rl.write()` types into the line, and on stdin the rest of the line completes it.
