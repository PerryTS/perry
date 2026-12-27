### HTTP, HTTP/2 and fetch: endless waits and wrong data

- `new http.ClientRequest()` takes the arguments of `http.request()`, and a subclass can override and call its methods.
- The `signal` of a `net` socket and of `http2session.request()` works, and `stream.addAbortSignal()` calls the stream's own `destroy()`. An aborted HTTP/2 stream closes with CANCEL.
- An HTTP/2 request closed with a code while its session still connects emits `'close'`.
- An HTTP/2 request with a body leaves with the data of the same turn, so its server cannot answer between the two.
- `http2` sessions pass the session and its socket to `'connect'`, and a server session has its own `'stream'` event.
- A client that resets an HTTP/2 connection gives `'sessionError'` and an error on the session and its streams.
- `write()` in a TLS `'secureConnection'` listener leaves after the listener, so a `destroy()` in it drops the data. On macOS the client no longer stays connected.
- `fetch()` sends a request once. One that fails on a reused connection is not repeated, and a connection is reused only after the loop has polled once, so that a close behind the last response is seen. Idle connections are given up as undici does it: after 4 seconds, or 2 seconds before the server's `Keep-Alive` timeout. A connection closed before the response is a `SocketError` with the code `UND_ERR_SOCKET`.
- Header fields, trailers and reason phrases are latin1 in both directions, for HTTP/1, HTTP/2 and `fetch()`. A request header that is not UTF-8 is kept. As in Node, a response head that leaves in one piece with a string for UTF-8 is UTF-8.
- `writeContinue()` and `writeProcessing()` throw `ERR_HTTP_HEADERS_SENT` after the head was sent, and run their callback.
- The HTTP/2 compat response throws `ERR_HTTP2_INVALID_STREAM` for a body after the client reset the stream, and takes `statusCode` at any time.
