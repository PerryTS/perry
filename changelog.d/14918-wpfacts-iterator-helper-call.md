Whole-program facts: an `Iterator.prototype` helper called with a program
object as `this` (`Iterator.prototype.toArray.call(plainIterator)`,
`P.map.call(it, cb)`) now reaches the receiver's `next` and the helper's
callback. The global `Iterator` is a modeled namespace whose `prototype` is
`%IteratorPrototype%`, and a helper on a non-builtin receiver runs
GetIteratorDirect (ECMA-262 27.1.4): it reads and calls the receiver's `next`
and feeds the values to the helper. With dead-body removal on, those bodies
were compiled to a trap and the program died with SIGTRAP (#14918).
