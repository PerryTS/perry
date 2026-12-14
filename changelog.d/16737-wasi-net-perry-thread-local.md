- **WASI socket state on the thread-local fast path.** `wasi_net`'s socket
  state is declared with `perry_thread_local!`, like the rest of `wasi_net`,
  instead of a raw `thread_local!`.
