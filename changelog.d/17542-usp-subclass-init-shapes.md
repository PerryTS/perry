- **`class C extends URLSearchParams` with a record or pairs init.** `super(init)`
  constructs through `%URLSearchParams%`, which read only a string init, so
  `new C({ a: "1" })`, `new C([["a", "1"]])`, a `Map` or another
  `URLSearchParams` built an empty instance and an invalid tuple was accepted.
  The subclass now takes every init shape the direct constructor takes,
  including the `ERR_INVALID_TUPLE` check (#17159).
