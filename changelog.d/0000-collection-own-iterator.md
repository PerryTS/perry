fix: iterating a `Map` or a `Set` uses an own `[Symbol.iterator]` that `Object.defineProperty` put on it, as a value or as a getter.
