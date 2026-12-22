Typed-array, `Buffer`, `DataView`, `ArrayBuffer`, `Array` and `Date` methods
read every argument where it is when they convert it. An object argument after
the first was read from its old address when an earlier argument's `valueOf`
ran a garbage collection, which gave a wrong result or a crash
(`bytes.slice({ valueOf }, { valueOf })`).
