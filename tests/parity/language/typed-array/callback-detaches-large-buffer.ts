// A buffer of more than 4096 bytes that the callback hands over: its bytes are
// gone from the array, and every later element is `undefined`.
const handOver: [string, (buffer: ArrayBuffer) => void][] = [
  ['transfer', (buffer) => (buffer as any).transfer()],
  ['structuredClone', (buffer) => structuredClone(buffer, { transfer: [buffer] })],
]
for (const [name, detach] of handOver) {
  for (const Kind of [Float64Array, Float32Array, BigInt64Array, Uint8Array] as any[]) {
    for (const method of ['forEach', 'map', 'filter', 'every', 'some', 'find', 'findIndex', 'reduce', 'reduceRight']) {
      const array = new Kind(8192)
      let present = 0
      let lost = 0
      const callback = (...args: any[]) => {
        const value = method.startsWith('reduce') ? args[1] : args[0]
        if (value === undefined) lost++
        else present++
        if (present + lost === 1) detach(array.buffer)
        if (method === 'map') return Kind === BigInt64Array ? 0n : 0
        return method === 'every'
      }
      if (method.startsWith('reduce')) array[method](callback, 0)
      else array[method](callback)
      console.log(name, Kind.name, method, present, lost, array.length)
    }
  }
}
