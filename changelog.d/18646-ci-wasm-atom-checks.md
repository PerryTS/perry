Fixed a WASI image check that counted a key's colour metadata as a second copy of the key. Fixed calls through `call` and `apply` on functions returned by the browser. Kept physical stack frames on Windows when the COFF stack map cannot encode an inlined call. Updated Wasmtime to 48.0.12 and the Linux tray and media controls to zbus 6.9.0. Fixed a debug assertion when checking a private member on a missing receiver. Released web widget state and callbacks when their owning rows are discarded.

Fixed zero-argument method calls on Blob and File from node:buffer. Buffer searches now treat non-finite end positions as zero, matching Node.

Fixed array destructuring on the web target and preserved the current class and its captures in methods and static blocks.

Preserved IPv6 zones in DNS lookups, fixed worker shutdown through `cluster.disconnect()`, linked worker stdio sockets for cluster imports, and fixed child-process event delivery and Unix descriptor inheritance. Closed spare listener descriptors on worker teardown and distinguished interrupted HTTP/2 streams from completed responses.

Kept native arguments valid when a growing string needs a flat copy. Reading a string's truth value or enumerating its key no longer closes the backing buffer.
