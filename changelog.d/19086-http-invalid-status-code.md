A `node:http` response refuses a status outside 100 to 999, or one that is no
number, with `ERR_HTTP_INVALID_STATUS_CODE`, from `writeHead()` and from a
`statusCode` that the first `write()`, `flushHeaders()` or `end()` uses. It
answered 200, or 500 without running the handler's `catch`. A status given as a
string of digits is sent as that number.
