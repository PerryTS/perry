### HTTP, TLS, fs, streams, readline, workers and child processes: wrong data, lost data and endless waits

- An HTTP/1 response with `content-length` and `transfer-encoding` together is sent as Node sends it, and no longer becomes a 500.
- A write or an `end()` with data on a closed `net` or TLS socket calls its callback with the error of Node.
- A sync write of a `FileHandle` writer beside a pending async one is refused, `FileHandle.close()` waits for an open writer, and `writev()` on a handle opened with "r" rejects with `EBADF`. A read stream with `start` leaves the file position of its handle where it was.
- The output of a child process that is over ends before its `'exit'` event. (#18160)
- A program that reads stdin no longer prints "memory allocation of 8192 bytes failed" at its exit. (#18571)
- `postMessageToThread(0, ...)` reaches the main thread.
- A `for await` loop that leaves a stream early destroys it with an `AbortError`, and over a stream with an encoding it joins what is buffered. `push()` and `unshift()` refuse an unknown encoding, and object mode keeps empty chunks beside an encoding. `Readable.toWeb(from).cancel()` calls `return()` once.
- `for await` works on a `readline` interface held in an `any` value. A listener gets the interface as `this`, `setMaxListeners()` checks its argument, and `rawListeners()` gives the wrappers of `once()`.
- `'close'` of a TLS server socket passes `hadError`, and a network error on it has its `code`.
