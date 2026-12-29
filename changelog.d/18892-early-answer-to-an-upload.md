An HTTP handler that cancels the web stream of a request (`Readable.toWeb(req)`) can still answer, as in Node. The cancel closed the connection with the rest of the upload unread, and the client got no response.
`keepAliveTimeout` now also closes a connection whose request was answered before its body had arrived, once the client sends no more of that body.
The callback of `req.setTimeout()` hears the timeout of the request, as in Node, also once the request was answered early. The next request on a connection is served at once when it arrives in one packet with the rest of an answered upload.
A web reader that cancels without a reason destroys the Node stream behind it with an `AbortError`, as in Node: `errored` was `null` and there was no `'error'` event.
The socket of a connection hears `'timeout'` when the keep-alive limit ends, as in Node.
A timeout that a program sets on a socket or a request after the response finished takes the place of the keep-alive limit, and `setTimeout(0)` turns that limit off, as in Node.
A web reader that cancels the `stdout` of a child process, or a socket, without a reason also destroys it with an `AbortError`.
