Whole-program facts: `super(iterable)` into `Map`, `WeakMap`, `Set` or
`WeakSet` now reaches the subclass's `set` / `add` override. The collection
constructors call the adder looked up on the new instance once per entry
(ECMA-262 24.1.1.2 AddEntriesFromIterable, 24.2.1.1); the facts ran the
native constructor without that call, so with dead-body removal on an
overriding `set` was a trap and the program died with SIGTRAP (#15072).
