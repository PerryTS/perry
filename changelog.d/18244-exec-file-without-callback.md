`child_process.exec()` and `execFile()` without a callback return a ChildProcess at once, as in Node. They ran the program to its end and returned its output as a string. A program that cannot be started gives the child its `error` and `close` events.

The child's `stdout` and `stderr` have the call's encoding (`utf8` unless `encoding` says otherwise), so their `data` events carry strings; they carried Buffers. `maxBuffer` counts text as Node does. `signal` ends a child that is running: the callback and the child's `error` event get an `AbortError`. It was read only before the start.
