### HTTP, HTTP/2, TLS and readline: wrong data, lost data and endless waits

- `res.write(text, encoding)` and `res.end(text, encoding)` of an HTTP/1 server send the bytes that the encoding names. A response without a server sends a binary body unchanged.
- A body that is longer or shorter than its `content-length` is sent as it is. With `strictContentLength` it throws `ERR_HTTP_CONTENT_LENGTH_MISMATCH`.
- The sockets of a TLS server have the stream state fields (`writableEnded`, `writableFinished`, `readableEnded`, `destroyed`, `errored` and the others), also after they closed. A network error sets `errored` and destroys the socket, and `errored` keeps the error object. `net` and TLS client sockets report the fields at each step as Node does.
- A `readline` interface has `emit()`, `eventNames()`, `listeners()`, `rawListeners()`, `getMaxListeners()` and `setMaxListeners()`, and `events.once()` on it resolves. All methods work on an interface held in an `any` value, and a closed interface over a stream is freed.
- An HTTP/2 request closed before its session connects is sent and reset.
- HTTP/2 drops a header field whose value has CR or LF, and the compat response throws `ERR_HTTP2_HEADERS_SENT` after the head was sent.
- `Headers`, `Request`, `Response` and `fetch()` throw a `TypeError` for a header character above 0xFF. An object with one name in two cases gives one header with both values.
- A client response has `rawTrailers` and `trailersDistinct`, and trailers keep their order and case on the wire. `session.socket` of an HTTP/2 client has its addresses and ports.
- `finished()` on a client request gives `ERR_STREAM_PREMATURE_CLOSE` after `abort()`.
- The state of a `FileHandle.writer()` goes with the writer, and a call no longer looks through all writers.
- `rl.emit("line", text)` on a `readline` interface reaches a `for await` loop over it.
- An `EventEmitter` method called on a number no longer reads its bits as an address, which could end the program. Methods called on a primitive, `null` or `undefined` throw the `TypeError` of Node, and so does `stream.finished()` on a value that is no object. (#18570)
