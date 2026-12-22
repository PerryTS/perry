- **`class C extends URLSearchParams` with a record or pairs init.** `super(init)`
  constructs through `%URLSearchParams%`, which read only a string init, so
  `new C({ a: "1" })`, `new C([["a", "1"]])`, a `Map` or another
  `URLSearchParams` built an empty instance and an invalid tuple was accepted.
  The subclass now takes every init shape the direct constructor takes,
  including the `ERR_INVALID_TUPLE` check (#17159).
- **`new URLSearchParams(object)` reads the object as node does.** Generators,
  `Headers` and any other iterable are read through `Symbol.iterator`; a record
  gives its own enumerable properties in key order, with getters, Proxies,
  functions and the empty key included; a symbol init or key throws, a `null`
  init is the string `"null"`, and a lone surrogate reads as one U+FFFD.
