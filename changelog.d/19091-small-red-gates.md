### Fixed

- `crypto.getCipherInfo` throws `ERR_INVALID_ARG_TYPE` for a missing name, for one that is no string or number, and for options that are no object, as Node does.
- `closed`, `destroyed`, `writableEnded`, `writableFinished`, `writableObjectMode` and `writableCorked` of `process.stdout` and `process.stderr` are `false` or `0` instead of `undefined`.
- A program that uses `Temporal` or `Intl` without a date formatter builds again.
