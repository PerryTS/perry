`encoding` of a `StringDecoder` is an own property for `Object.hasOwn`, property
descriptors, writes and `delete`, not only for `Object.keys`.
`propertyIsEnumerable` answers for the own properties of every native object.
`String(x)`, templates and `join` run a `toString`, `valueOf` or
`Symbol.toPrimitive` that the program puts on such an object.
