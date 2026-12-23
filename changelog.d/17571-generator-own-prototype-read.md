A generator or async generator method written with a computed or symbol key, or
as a static method, has its own `prototype` again, inheriting from
`%GeneratorPrototype%` or `%AsyncGeneratorPrototype%`. Reading it used to give
that shared object itself, so `Object.getPrototypeOf(m.prototype)` and
`Object.getPrototypeOf(m()) === m.prototype` differed from Node (#17242).
