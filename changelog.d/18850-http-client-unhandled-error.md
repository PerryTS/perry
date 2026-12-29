A client request (`http.get`, `http.request`, `https`) that fails with no `error` listener is an uncaught exception, as in Node. The error was dropped and the program went on or exited with 0.
