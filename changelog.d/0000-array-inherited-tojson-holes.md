`JSON.stringify` calls a `toJSON` that an array inherits from `Array.prototype`
or from a prototype set with `Object.setPrototypeOf`; it only looked at
`Object.prototype` before. With a replacer or an indent, a hole now reads what
the array's prototype holds at that index instead of writing `null`. The
`--target web` FFI tape leaves both cases to the JSON path.
