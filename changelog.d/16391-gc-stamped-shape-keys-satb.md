- **GC: a shape's keys array freed during an incremental mark.** Stamping a
  new shape on a receiver that the cycle had already traced (or that was
  born marked) left the shape's keys array unshaded, so the incremental full
  could sweep it while the receiver still named it, and hole reuse then
  overwrote the keys. The stamp now logs the keys slot through the SATB
  pre-store while marking.
