// `@@species` that shrinks or detaches the buffer of the source of `map`: the
// callback runs for every index, with `undefined` for a lost element. `filter`
// stores the `undefined` elements it kept by the kind of its result.
const TypedArray = Object.getPrototypeOf(Int8Array)
let read = () => {}
let Species: unknown
Object.defineProperty(TypedArray, Symbol.species, {
  configurable: true,
  get() {
    read()
    return Species
  },
})
// Node uses a replaced `@@species` only when a `constructor` is replaced too.
Object.defineProperty(Uint32Array.prototype, 'constructor', { value: Int32Array, configurable: true })

for (const Kind of [Float32Array, Float64Array, Uint8Array] as any[]) {
  for (const [name, result] of [['another kind', Uint16Array], ['the default', undefined]] as [string, unknown][]) {
    for (const length of [4, 8192]) {
      for (const loss of ['resize', 'transfer']) {
        const size = Kind.BYTES_PER_ELEMENT
        const buffer = new (ArrayBuffer as any)(length * size, { maxByteLength: length * size })
        const array = new Kind(buffer).fill(5)
        Species = result
        read = () => {
          read = () => {}
          if (loss === 'resize') buffer.resize(size)
          else buffer.transfer()
        }
        let present = 0
        const mapped = array.map((value: number) => {
          if (value !== undefined) present++
          return 1
        })
        console.log(Kind.name, name, length, loss, present, mapped.length, mapped[length - 1])
      }
    }
  }
}

read = () => {}
Species = Float64Array
for (const Kind of [Float32Array, Uint8Array] as any[]) {
  const array = new Kind([1, 2, 3])
  const kept = array.filter((value: number) => {
    if (value === 1) array.buffer.transfer()
    return true
  })
  console.log(Kind.name, 'filter into Float64Array', kept.join())
}
