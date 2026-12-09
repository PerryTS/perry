`%TypedArray%.prototype.lastIndexOf` borrowed for a Buffer, a plain `Uint8Array`
or a subclass instance reads a `NaN` or explicit `undefined` `fromIndex` as
index 0; only an absent argument starts at the last element.
A Node `Buffer` reached through a declared `number[]` or `Uint8Array` type now
searches with its own `Buffer.prototype` `indexOf`, `lastIndexOf` and
`includes`. A borrowed `%TypedArray%` search converts `fromIndex`, running its
`valueOf`, even when the needle is not a byte value.
