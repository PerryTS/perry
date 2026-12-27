- **Native files: a small function with a rare slow path is inlined.** A
  function of a few statements that called a large one, as in `if (frame === 0)
  return load(n)`, stayed a call in every loop when nothing else called the
  large one: LLVM had merged the two first. Perry now judges a native function
  by its own body and inlines the small ones before.
