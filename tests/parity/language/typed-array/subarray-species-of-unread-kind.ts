// `%TypedArray%[Symbol.species]` replaced through one kind counts for another
// kind that the program has never read.
Object.defineProperty(Uint32Array.prototype, 'constructor', { value: Int32Array, configurable: true })
const TypedArray = Object.getPrototypeOf(Uint32Array)
Object.defineProperty(TypedArray, Symbol.species, { value: Uint16Array, configurable: true })
console.log(new Float32Array(4).subarray(0, 2).constructor.name)
