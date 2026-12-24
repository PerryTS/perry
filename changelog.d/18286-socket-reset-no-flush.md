`socket.resetAndDestroy()` closes at once: with 64 KB or more waiting for a peer that does not read, the socket stayed open. A pipe or TLS socket throws ERR_INVALID_HANDLE_TYPE while it connects too.
