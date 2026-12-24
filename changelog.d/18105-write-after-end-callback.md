### Fixed

- `write()` after `end()` gives its callback `ERR_STREAM_WRITE_AFTER_END`, then emits `'error'` and destroys the stream, in Node's order (#17595).
- Destroying a writable stream gives the error to the callbacks of buffered writes and of a pending `end()`, and `stream.errored` is set at once.
- `write()` and `end()` throw `ERR_INVALID_ARG_TYPE` and `ERR_UNKNOWN_ENCODING` for a chunk or an encoding Node refuses.
- `stream.finished()` handles an `'error'` that has no other listener.
- `pipeline()` refuses a finished or destroyed destination with `ERR_STREAM_UNABLE_TO_PIPE`. A generator or an array that is piped into one fails; it reported success before when the destination was destroyed.
