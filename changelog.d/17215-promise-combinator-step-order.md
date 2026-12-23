- **Promise combinators step their iterable one value at a time.**
  `Promise.all`, `allSettled`, `any` and `race` over a program iterator (a
  generator, an object or array with its own `[Symbol.iterator]`) run
  `C.resolve` and `then` for each value before calling `next()` again, as
  Node does, instead of draining the iterator first. A throw from those steps
  closes the iterator (`return()`) before the result promise rejects (#16410).
