Whole-program facts use a passed plain-object test. Where
`Object.getPrototypeOf(x) === Object.prototype` is true (also written with
`==`, turned round, negated, or with `Reflect.getPrototypeOf`), `x` no longer
holds class instances, arrays, functions or built-in objects whose prototype
is surely another object. A walk behind that test is analysed for plain
objects only.
