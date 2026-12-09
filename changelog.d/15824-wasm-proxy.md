`--target web`: `new Proxy` and `Proxy.revocable` make proxies whose operations run the handler's traps, so `Array.isArray` of a proxied array is `true` and a revoked proxy throws.

`--target web`: a function declaration that reads `this` takes the receiver of a method call, `call`, `apply` or `bind`, and `new` on a function value constructs; a function expression has a `prototype` object its instances inherit; `new` on an arrow, async or generator function throws a TypeError.

`--target web`: `obj[key](args)` with a computed key (a symbol, a variable, an index) calls the method with `obj` as its receiver, so `gen[Symbol.iterator]()` is `gen` and `o[key]()` sees `this` (#15929).
