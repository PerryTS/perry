`http2Server.emit('connection', socket)` serves a plaintext `net.Socket` that
the program accepted itself, also after it read the first bytes and put them
back with `unshift`. Until now only the listeners ran and the client hung.
