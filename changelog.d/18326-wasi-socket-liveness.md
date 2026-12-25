On WASI, pending TCP connects, writes and shutdowns finish before exit even after `socket.unref()`. An idle socket that has stopped reading or never started reading no longer keeps the process alive.
