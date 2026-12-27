An object spread and `Object.assign` copy the elements and the named properties of a typed array. `{ ...new Float64Array([1.5]) }` was `{}`; only `Uint8Array` and `Buffer` sources were copied.
