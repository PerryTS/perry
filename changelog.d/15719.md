`URLSearchParams` `entries()`, `keys()`, `values()` and `[Symbol.iterator]()` return a
`URLSearchParams Iterator` that walks the live list: a pair appended during iteration is
seen, the `@@toStringTag` is `URLSearchParams Iterator`, and a result object prints `done`
before `value` like node. URL record stores take the inline slot store, and `origin` is a
slice of `href` for special schemes without credentials.
