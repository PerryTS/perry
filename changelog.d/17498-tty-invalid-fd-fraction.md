A `tty.ReadStream`/`WriteStream` built on a fractional fd throws `ERR_INVALID_FD` with the fd as JavaScript prints it (`"fd" must be a positive integer: 1.5`), not truncated to an integer.
