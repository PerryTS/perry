- **`fs.mkdirSync` and `fs.mkdir` reject `mode: null`.** `{ mode: null }`
  now throws `ERR_INVALID_ARG_TYPE` like Node instead of creating the
  directory with the default mode; `fs.promises.mkdir` keeps the default, as
  Node does.
