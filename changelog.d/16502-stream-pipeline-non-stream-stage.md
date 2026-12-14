`stream.pipeline()` and `stream/promises` `pipeline()` refuse a later stage
that is not a stream, function, iterable, promise or `{ readable, writable }`
pair with node's `ERR_INVALID_ARG_TYPE` (thrown by the callback form, a
rejection from the promise form); they used to wait forever.
