- **A class declared in a `for (let i …)` body keeps its self-binding.** The
  per-iteration clear of its evaluation owner no longer makes the owner a
  shared-mutable cell, so the class name inside and after the loop is the
  class instead of `undefined`.
