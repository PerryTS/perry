`fs.readvSync` and `fs.writevSync` validate `buffers` as an
`ArrayBufferView[]` and throw `ERR_INVALID_ARG_TYPE` like Node, instead of
crashing on a number or returning 0 for a string or object.
