On Windows, `fs`, `stream`, `dgram` and `net` give what Node gives there in more
places: the default `highWaterMark` of byte streams is 16384; `utimes`, `lutimes`,
`futimes` and `cp` with `preserveTimestamps` set the times; `chmod` sets the
read-only attribute and `access` sees it; errors name the resolved path and give
`EBADF` for a descriptor open for the other direction; a recursive `readdir` joins
with `\`; a port in use and a message too long are `EADDRINUSE` and `EMSGSIZE`;
and a bad pipe name is `EACCES`. A program whose source or output path has a letter
outside ASCII links.
