Host-runtime thread-locals (external GC hooks, native WebAssembly custody, host object and promise hooks, the per-thread `process.argv`) no longer pay a `_tlv_get_addr` call per read on macOS.
