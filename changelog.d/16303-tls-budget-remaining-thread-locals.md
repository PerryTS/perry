- **More runtime thread-locals on the hot TLS path.** The embedded-agent run
  id, the per-thread ArrayBuffer backing-byte total behind
  `process.memoryUsage().arrayBuffers`, the GC's SATB write-barrier log and
  the host restart's owed allocator purge are declared with
  `perry_thread_local!`, so a read no longer pays a `_tlv_get_addr` call on
  macOS. Two stale counts in the cold thread-local allowlist are re-recorded.
