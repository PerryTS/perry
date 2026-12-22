- **More proper tail calls under `--platform bun`.** A function that builds
  an object literal or calls `Array.prototype.push` before its tail call now
  also reuses its caller's frame: the runtime helpers those lower to only
  borrow the function's stack slots for the duration of their own call. The
  default (Node) build is unchanged.
