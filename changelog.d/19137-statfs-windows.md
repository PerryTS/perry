`fs.statfs()`, `fs.statfsSync()` and `fs.promises.statfs()` report the volume of
the path on Windows. They returned 0 in every field there, so a program that
asked for the free space saw a full disk, and a path that does not exist gave
the same record from `statfsSync` and the promise form instead of `ENOENT`.
