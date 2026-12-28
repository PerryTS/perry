// `%TypedArray%[Symbol.species]` replaced with `undefined`: the result keeps the
// kind of the array. Each array is of a kind that the program has not read.
Object.defineProperty(Uint32Array.prototype, 'constructor', { value: Int32Array, configurable: true })
const TypedArray = Object.getPrototypeOf(Uint32Array)
Object.defineProperty(TypedArray, Symbol.species, { value: undefined, configurable: true })
const results = [
  new Float32Array([1, 2, 3, 4]).subarray(1, 3),
  new Float64Array([1, 2, 3, 4]).slice(1, 3),
  new Int16Array([1, 2, 3, 4]).map((value) => value + 1),
  new Int8Array([1, 2, 3, 4]).filter((value) => value > 2),
  new Uint8Array([1, 2, 3, 4]).slice(1, 3),
]
for (const result of results) console.log(result.constructor.name, result.join())
