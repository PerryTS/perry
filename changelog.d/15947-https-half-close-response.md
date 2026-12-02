- **HTTPS half-close.** A client that sent its request and then ended its side
  of the TLS connection (`socket.end(request)`) got no response, even from a
  handler that answered at once. The peer's EOF arrived with the request and
  aborted it before the handler ran. The EOF now waits until the queued
  request has been dispatched, as in Node.
