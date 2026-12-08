Whole-program facts: an iterator helper (`map`, `filter`, `toArray`,
`forEach`, ...) called on a program iterator (`class MyIt extends Iterator`,
an `Object.create(%IteratorPrototype%)` object with its own `next`) now
reaches that iterator's `next`. The helpers run GetIteratorDirect (ECMA-262
27.1.4) and call the receiver's `next`; the facts treated every receiver
whose chain reaches %IteratorPrototype% as a builtin iterator, so with
dead-body removal on `next` was a trap and the program died with SIGTRAP
(#15069).
