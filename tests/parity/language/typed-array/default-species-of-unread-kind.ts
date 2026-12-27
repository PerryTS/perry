// The result keeps the kind of the array while `%TypedArray%[Symbol.species]`
// is not replaced: with `%TypedArray%` as it was, and after a write of another
// property. No kind is read before the last line.
const TypedArray = Object.getPrototypeOf(Uint32Array)
const cutEachKind = () => [
  new Float32Array([1, 2, 3, 4]).subarray(1, 3),
  new Float64Array([1, 2, 3, 4]).slice(1, 3),
  new Int16Array([1, 2, 3, 4]).map((value) => value + 1),
  new Int8Array([1, 2, 3, 4]).filter((value) => value > 2),
  new Uint8Array([1, 2, 3, 4]).slice(1, 3),
]
const untouched = cutEachKind()
Object.defineProperty(TypedArray, 'from', { value: () => 'replaced', configurable: true })
const otherProperty = cutEachKind()
for (const result of [...untouched, ...otherProperty]) console.log(result.constructor.name, result.join())
