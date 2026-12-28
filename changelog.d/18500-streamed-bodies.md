An HTTP/2 server hands a request to the program with its headers, on the compat
API and on `'stream'`, and the body follows as it arrives. A body above about
10 MB no longer hangs, and one that nobody reads holds its client back instead
of filling the memory. `request.trailers` and `rawTrailers` of an HTTP/2 request
have what the client sent, and `request.pipe()` waits for a slow destination. An
accepted TLS socket has `pipe()` and `unpipe()`, and a socket that pipes into an
accepted TLS socket goes on after its `'drain'`.
`readable` and `readableEnded` of an HTTP/2 request follow its `'end'`, and
`finished()` and `pipeline()` report a body that the client cut.
An HTTP/2 server closes the connection of a client that keeps resetting streams
or ignores the flow-control window, and takes `streamResetBurst` and
`streamResetRate`.
