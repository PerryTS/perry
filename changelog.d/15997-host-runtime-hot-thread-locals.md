The external GC hooks, native WebAssembly custody, host object and promise
hooks, and the per-thread `process.argv` cache are declared with
`perry_thread_local!` instead of raw `thread_local!`, so a read no longer pays
a `_tlv_get_addr` call on macOS and the `tls-budget` thread-local policy check
passes again.
