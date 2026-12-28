// A getter as `%TypedArray%[Symbol.species]` runs once in each call, with the
// constructor of the array as `this`: before the callbacks of `map`, and after
// those of `filter`. The first call on each kind comes before any read of it.
Object.defineProperty(Uint32Array.prototype, 'constructor', { value: Int32Array, configurable: true })
const TypedArray = Object.getPrototypeOf(Uint32Array)
const events: string[] = []
Object.defineProperty(TypedArray, Symbol.species, {
  configurable: true,
  get() {
    events.push(`species of ${this.name}`)
    return Uint16Array
  },
})
const print = (label: string, result: { constructor: Function; join(): string }) => {
  console.log(label, result.constructor.name, result.join(), '|', events.join(', '))
  events.length = 0
}
const addOne = (value: number) => {
  events.push('callback')
  return value + 1
}
const isLarge = (value: number) => {
  events.push('callback')
  return value > 1
}
print('subarray', new Float32Array([1, 2]).subarray(0, 1))
print('slice', new Float64Array([1, 2]).slice(1))
print('map', new Int16Array([1, 2]).map(addOne))
print('filter', new Int8Array([1, 2]).filter(isLarge))
const bytes = new Uint8Array([1, 2])
print('subarray', bytes.subarray(0, 1))
print('slice', bytes.slice(1))
print('map', bytes.map(addOne))
print('filter', bytes.filter(isLarge))
