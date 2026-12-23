`node:http2` servers follow Node when a listener throws, when a stream reads its request, and when it ends:

- A throw out of a server, session or stream listener, or out of a callback of `write()`, `end()`, `close()`, `settings()` or `ping()`, reaches `uncaughtException` listeners, and the server and the session keep serving.
- A server `Http2Stream` delivers its request body (`'data'`, `'readable'`, `read(size)`, `pipe()`, `for await`) and answers with `write()`, `end()`, `respond()` and `destroy()`. A `'stream'` listener that does not answer leaves the stream open instead of sending an empty 200.
- The body arrives after the listeners of the request's event, so `pause()`, `setEncoding()` and `removeListener()` of the same turn count.
- `close()`, `destroy()`, `end()`, a reset from the client and the end of the session give Node's events in Node's order. A body that had arrived can still be read after `close()`, and a loop over a stream that closed before its body came rejects instead of ending as if the body were empty.
- `destroy()` of the compat request leaves the stream and the connection open, so the response can still be sent.
- `setTimeout()` of a stream and of the compat request and response works.
- `respond()`, `close()`, `write()`, `end()` and the listener methods reject bad arguments with Node's errors. `write()` and `end()` of an `http` or `http2` response throw for a chunk that is not a string or bytes; an object could crash the process.
- `respondWithFile()` and `respondWithFD()`, which are not implemented, throw and reset the stream instead of sending an empty 200.
- The request and the response of a cancelled stream are released while the session goes on, and each `settings()` or `ping()` callback runs on the acknowledgement of its own frame.
