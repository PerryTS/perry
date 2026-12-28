// A callback that shrinks or detaches the buffer of its own array: the method
// still visits every index of the start, and a lost element is `undefined`.
const kinds: [string, any, any[]][] = [
  ['Float64Array', Float64Array, [1.5, 2.5, 3.5, 4.5]],
  ['BigInt64Array', BigInt64Array, [1n, 2n, 3n, 4n]],
  ['Uint8Array', Uint8Array, [1, 2, 3, 4]],
]
const losses: [string, (buffer: any, size: number) => void][] = [
  ['resize', (buffer, size) => buffer.resize(size)],
  ['transfer', (buffer) => buffer.transfer()],
  ['structuredClone', (buffer) => structuredClone(buffer, { transfer: [buffer] })],
]
const answers: [string, any][] = [
  ['forEach', undefined],
  ['map', 0],
  ['filter', true],
  ['every', true],
  ['some', false],
  ['find', false],
  ['findIndex', false],
  ['findLast', false],
  ['findLastIndex', false],
]
const show = (value: any) => (ArrayBuffer.isView(value) ? `[${(value as any).join()}]` : String(value))

for (const [name, Kind, values] of kinds) {
  for (const [loss, lose] of losses) {
    const visit = (method: string, run: (array: any, see: (value: any) => void) => any) => {
      const size = Kind.BYTES_PER_ELEMENT
      const buffer = new (ArrayBuffer as any)(4 * size, { maxByteLength: 8 * size })
      const array = new Kind(buffer)
      array.set(values)
      const seen: string[] = []
      let result: string
      try {
        result = show(
          run(array, (value) => {
            seen.push(String(value))
            if (seen.length === 1) lose(buffer, size)
          }),
        )
      } catch (error: any) {
        result = error.name
      }
      console.log(name, loss, method, seen.join(), result)
    }
    for (const [method, answer] of answers) {
      visit(method, (array, see) =>
        array[method]((value: any) => {
          see(value)
          return method === 'map' && name === 'BigInt64Array' ? 0n : answer
        }),
      )
    }
    for (const method of ['reduce', 'reduceRight']) {
      visit(method, (array, see) =>
        array[method]((count: number, value: any) => {
          see(value)
          return count + 1
        }, 0),
      )
    }
  }
}
