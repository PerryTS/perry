Streams, sockets, stdio, HTTP, fetch and buffers no longer lose data, wait for ever or answer with success where Node 26 reports an error:

- `destroy(err, cb)`, `end(cb)` and `write(chunk, cb)` of `node:stream`, `net`, `tls`, `http` and `http2` call each callback once, with Node's arguments. `socket.destroySoon()` exists.
- `process.stdout.end()` and `process.stderr.end()` write their last chunk, take an encoding and a callback, and refuse later writes until the stream has finished. The callback of `write` gets `null`.
- `server.timeout` and `server.setTimeout()` of `node:http` and `node:https` close an idle connection or emit `'timeout'`, and `res.setTimeout()` works.
- Destroying a `Readable.fromWeb()` stream cancels its source. `Readable.from()` in byte mode emits the chunks that came before a refused one.
- `fetch` refuses `transfer-encoding`, `keep-alive`, `upgrade` and a wrong `content-length`, and a malformed response head has Node's error code.
- A `slice` of a `Buffer` that is out of bounds after a resize is an empty view at offset 0, as in Node.
- `JSON.stringify` of a typed array, `ArrayBuffer` or `DataView` includes properties added to it. A new property on a view or buffer that is not extensible is refused.
