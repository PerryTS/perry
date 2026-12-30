`util.isDeepStrictEqual(a, b, skipPrototype)` reads its third argument. `util.inspect` and `console.log` print the
`Symbol.toStringTag` of a class getter, a prototype or a hidden own property beside the class name, as Node does,
and a `TextEncoder` as `{ encoding: 'utf-8' }`.
