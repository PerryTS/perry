// The conversion of `byteOffset` or `byteLength` shrinks or detaches the buffer:
// the constructor checks the buffer again and throws, instead of making a view
// that does not fit.
const losses: [string, (buffer: any) => void][] = [
  ['shrink to 8', (buffer) => buffer.resize(8)],
  ['shrink to 40', (buffer) => buffer.resize(40)],
  ['detach', (buffer) => buffer.transfer()],
  ['grow', (buffer) => buffer.resize(128)],
]
const attempt = (label: string, lose: (buffer: any) => void, make: (buffer: any, operand: (n: number) => any) => DataView) => {
  const buffer = new (ArrayBuffer as any)(64, { maxByteLength: 128 })
  const operand = (answer: number) => ({
    valueOf() {
      lose(buffer)
      return answer
    },
  })
  let view: DataView
  try {
    view = make(buffer, operand)
  } catch (error: any) {
    console.log(label, 'throws', error.name)
    return
  }
  console.log(label, 'makes', view.byteOffset, view.byteLength)
}
for (const [name, lose] of losses) {
  attempt(`${name}, length 32 at 0:`, lose, (buffer, operand) => new DataView(buffer, 0, operand(32)))
  attempt(`${name}, length 32 at 16:`, lose, (buffer, operand) => new DataView(buffer, 16, operand(32)))
  attempt(`${name}, length 0 at 48:`, lose, (buffer, operand) => new DataView(buffer, 48, operand(0)))
  attempt(`${name}, length 100 at 0:`, lose, (buffer, operand) => new DataView(buffer, 0, operand(100)))
  attempt(`${name}, offset 16:`, lose, (buffer, operand) => new DataView(buffer, operand(16)))
  attempt(`${name}, offset 48 and length 8:`, lose, (buffer, operand) => new DataView(buffer, operand(48), 8))
}
