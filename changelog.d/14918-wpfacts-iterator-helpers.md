Whole-program facts: an iterator helper (`map`, `filter`, `toArray`,
`forEach`, ...) on `%IteratorPrototype%` now reaches the receiver's `next`
and the helper's callback when the receiver is a program object, whether
the helper is called explicitly (`Iterator.prototype.toArray.call(plainIterator)`,
`P.map.call(it, cb)`, #14918) or inherited by a program iterator
(`class MyIt extends Iterator`, an `Object.create(%IteratorPrototype%)` object
with its own `next`, #15069). The global `Iterator` is a modeled namespace
whose `prototype` is `%IteratorPrototype%`, and a helper on a non-builtin
receiver runs GetIteratorDirect (ECMA-262 27.1.4): it reads and calls the
receiver's `next` and feeds the values to the helper. With dead-body removal
on, those bodies were compiled to a trap and the program died with SIGTRAP.
