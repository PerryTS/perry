Programs compile again for the web and for WASI. There, `socket.resetAndDestroy()` closes the connection normally, because these platforms cannot send a reset.
