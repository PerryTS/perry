- **A specialized clone that can throw keeps its stack frame.** Size-admitted
  spec clones are inlined only when their body is frame-silent, so
  `error.stack` lists the caller again.
