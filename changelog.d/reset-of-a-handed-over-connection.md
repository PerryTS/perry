- fix(http): a connection that is reset while an `upgrade`, `connect` or `clientError` listener
  has it, or before a WebSocket handshake ends, is closed and the server goes on.
- fix(fs): a closed read stream leaves no record behind.
- fix(net): `_readableState` and `_writableState` of a socket have the fields that packages read.
- fix(tls): a socket made with `new tls.TLSSocket()` is released once the program drops it.
