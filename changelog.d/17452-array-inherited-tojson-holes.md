`JSON.stringify` calls a `toJSON` that an array inherits from `Array.prototype`
or from a prototype set with `Object.setPrototypeOf`, including a callable
Proxy; it only looked at `Object.prototype` before. With a replacer or an
indent, a hole, or an index past a length that a getter shortened during the
walk, now reads what the array's prototype holds there instead of writing
`null`. With an indent, a Symbol element writes `null` instead of `""`, and a
BigInt element runs its `toJSON` or throws `TypeError` instead of writing its
digits. The `--target web` FFI tape leaves inherited `toJSON` and re-parented
arrays to the JSON path.
