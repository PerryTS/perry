- **Faster absent-key reads on functions before the runtime sets up its builtins.** Reading a key that a function
  does not have, such as `.prototype` on an arrow function, a method or a bound function, no longer falls back
  to the slow path while `Function.prototype` has not been created yet. The runtime answers from the fixed list
  of keys that `Function.prototype` and `Object.prototype` will have. These reads take 90% fewer instructions
  (arrow `.prototype` 3203 to 296). Async functions are not covered yet.
