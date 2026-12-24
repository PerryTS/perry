A `Request` built from a `ReadableStream`, an async iterable or a Node stream reads the body when it is consumed, so data that arrives later is no longer lost. `request.body` is then the stream itself, `clone()` and `new Request(request)` keep it, and an error of the stream rejects the read. An async iterable whose items come later is also read to its end by `Response`.

`new Request(url, { body: req })` and `new Response(req)`, with `req` a `node:http` request, read `req` to its end instead of taking the bytes that had arrived, and reject when the client aborts. `req.rawBody`, which Node does not have and which held only the bytes that had arrived, is gone; adapters that preferred it, such as the one of Hono, now read the stream.

`fetch` waits for the end of a stream body before it sends the request, rejects when the stream fails, and can be aborted meanwhile. An aborted `fetch` keeps no more bytes of its body. A body that is a locked or already read stream throws, as in Node.

`Response.json(data, init)` accepts `headers` given as pairs or as a plain record when the init is a variable.
