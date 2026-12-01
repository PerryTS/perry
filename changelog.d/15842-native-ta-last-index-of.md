`%TypedArray%.prototype.lastIndexOf` borrowed for a Buffer, a plain `Uint8Array`
or a subclass instance reads a `NaN` or explicit `undefined` `fromIndex` as
index 0; only an absent argument starts at the last element.
`Buffer#lastIndexOf` is unchanged.
