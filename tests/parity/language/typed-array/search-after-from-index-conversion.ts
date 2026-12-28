// The conversion of `fromIndex` detaches or shrinks the buffer. `indexOf` and
// `lastIndexOf` skip an index that is gone; `includes` reads it as `undefined`.
for (const Kind of [Float64Array, BigInt64Array, Uint8Array] as any[]) {
  const one: any = Kind === BigInt64Array ? 1n : 1
  for (const length of [4, 8192]) {
    for (const loss of ['resize', 'transfer']) {
      for (const method of ['indexOf', 'lastIndexOf', 'includes']) {
        const found = [undefined, one].map((needle) => {
          const size = Kind.BYTES_PER_ELEMENT
          const buffer = new (ArrayBuffer as any)(length * size, { maxByteLength: length * size })
          const array = new Kind(buffer).fill(one)
          const from = {
            valueOf() {
              if (loss === 'resize') buffer.resize(2 * size)
              else buffer.transfer()
              return method === 'lastIndexOf' ? length - 1 : 1
            },
          }
          return array[method](needle, from)
        })
        console.log(Kind.name, length, loss, method, found.join())
      }
    }
  }
}
