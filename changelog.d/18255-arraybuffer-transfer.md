`ArrayBuffer.prototype.transfer()` reuses the buffer's own unpinned native storage when the byte length stays the same. `transferToFixedLength()` does the same for fixed-length buffers.
