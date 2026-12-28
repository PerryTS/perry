// The value that a callback of `map` returns is converted before the bound of
// the result is checked: its `valueOf` runs for every index, and it can shrink
// or detach the buffer of the result or of the source.
const TypedArray = Object.getPrototypeOf(Int8Array)
const species = (value: unknown) =>
  Object.defineProperty(TypedArray, Symbol.species, { configurable: true, get: () => value })
// Node uses a replaced `@@species` only when a `constructor` is replaced too.
Object.defineProperty(Uint32Array.prototype, 'constructor', { value: Int32Array, configurable: true })

const kinds: [any, any, any][] = [
  [Float32Array, Float64Array, 9],
  [Int16Array, Uint8Array, 9],
  [BigUint64Array, BigInt64Array, 9n],
]
const losses: [string, (buffer: any, size: number) => void][] = [
  ['resize', (buffer, size) => buffer.resize(size)],
  ['transfer', (buffer) => buffer.transfer()],
]
for (const [Source, Result, value] of kinds) {
  for (const [name, lose] of losses) {
    for (const length of [4, 8192]) {
      const size = Result.BYTES_PER_ELEMENT
      const buffer = new (ArrayBuffer as any)(length * size, { maxByteLength: length * size })
      const result = new Result(buffer)
      species(function () {
        return result
      })
      let calls = 0
      new Source(length).map(() => ({
        valueOf() {
          if (++calls === 2) lose(buffer, size)
          return value
        },
      }))
      console.log('result', Result.name, name, length, calls, result.length, String(result[0]))
    }
  }
}

species(undefined)
for (const Kind of [Float64Array, Uint8Array] as any[]) {
  for (const [name, lose] of losses) {
    const size = Kind.BYTES_PER_ELEMENT
    const buffer = new (ArrayBuffer as any)(4 * size, { maxByteLength: 4 * size })
    const seen: string[] = []
    const result = new Kind(buffer).map((value: number) => {
      seen.push(String(value))
      return {
        valueOf() {
          if (seen.length === 1) lose(buffer, size)
          return 9
        },
      }
    })
    console.log('source', Kind.name, name, seen.join(), result.join())
  }
}
