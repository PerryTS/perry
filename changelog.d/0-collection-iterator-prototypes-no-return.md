A compiled program can no longer add a `return` method to the iterator
prototype of `Map`, `Set` or strings: the store throws a `TypeError`
(`Cannot add member %MapIteratorPrototype%.return: …`; `Reflect.set` and
`Reflect.defineProperty` answer `false`), as it already did for arrays. Node
allows it and calls the method when a `for...of` ends early; in a compiled
program a `for...of` over a typed `Map`, `Set` or string never called it, without
a word. Any other member may still be added, and a `return` on one iterator
object works as before.
