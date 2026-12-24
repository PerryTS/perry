### Fixed

- `pipeline()` no longer drops the chunks that wait for `'drain'` when its source had already ended at the start. It reported success although the sink had received only the first part.
- `pipeline()` fails with `ERR_STREAM_PREMATURE_CLOSE` when the program ends a destination before its source has ended. It reported success although the data was lost.
