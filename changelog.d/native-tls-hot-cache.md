The runtime's per-agent `#[thread_local]` directories (the shape, commit,
layout-image and identity-word directories, and the runtime's own reads of the
agent pointer block) are read through the hot thread-local cache on Apple
aarch64, so the method-call and own-key probes no longer call `_tlv_get_addr`.
Other targets keep the direct thread-pointer-relative access. The thread-local
policy check now also counts raw `#[thread_local]` statics that are read
directly.
