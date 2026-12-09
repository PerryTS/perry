The ArrayBuffer backing-bytes counter, the SATB write-barrier log, the embedded
agent's current run and the host restart purge flag are declared with
`perry_thread_local!` instead of raw `thread_local!`, so a read no longer pays
a `_tlv_get_addr` call on macOS and the `tls-budget` thread-local policy check
passes again.
