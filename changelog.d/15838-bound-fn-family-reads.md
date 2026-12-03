- **Faster `length`, `in` and `hasOwnProperty` on bound functions.** A function made by `bind` now answers its
  own `length` and its key checks from its fixed shape, until the program changes its own keys or reads its
  `name`. Before, every such read took the slow path. `bound.length` takes 70% fewer instructions (1065 to 320),
  `"prototype" in bound` 87% fewer (2544 to 323), and `bound.hasOwnProperty("prototype")` 58% fewer (1284 to 538).
  The macro benchmarks are unchanged.
