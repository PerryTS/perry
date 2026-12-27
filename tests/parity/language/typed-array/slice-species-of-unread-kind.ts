// `%TypedArray%[Symbol.species]` replaced through one kind counts for `slice`
// of two kinds that the program has never read.
Object.defineProperty(Uint32Array.prototype, 'constructor', { value: Int32Array, configurable: true })
const TypedArray = Object.getPrototypeOf(Uint32Array)
Object.defineProperty(TypedArray, Symbol.species, { value: Uint16Array, configurable: true })
const floats = new Float32Array([1, 2, 3, 4]).slice(1, 3)
const bytes = new Uint8Array([1, 2, 3, 4]).slice(1, 3)
console.log(floats.constructor.name, floats.join())
console.log(bytes.constructor.name, bytes.join())
