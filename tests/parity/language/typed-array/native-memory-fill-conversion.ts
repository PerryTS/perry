// `NativeMemory.fillU32` converts its value before it writes. The conversion can
// collect garbage, or give the bytes of the view to another buffer.
// Node has no NativeMemory: the ReferenceError there selects a stand-in.
const fillWords = (buffer: ArrayBuffer, value: any) => {
  try {
    // Only the call holds the view.
    NativeMemory.fillU32(new Uint32Array(buffer), value)
  } catch (error) {
    if (!(error instanceof ReferenceError)) throw error
    const view = new Uint32Array(buffer)
    const word = Number(value)
    if (view.length) view.fill(word)
  }
}
const count = (buffer: ArrayBuffer, word: number) => new Uint32Array(buffer).filter((found) => found === word).length

let kept: unknown[] = []
const allocate = () => {
  for (let i = 0; i < 5000; i++) {
    const item = { index: i, text: `item ${i}`, list: [i, i + 1] }
    if (i % 100 === 0) kept.push(item)
  }
}
for (const words of [4, 8192]) {
  const buffer = new ArrayBuffer(words * 4)
  fillWords(buffer, { valueOf() { allocate(); return 7 } })
  console.log('collects', words, count(buffer, 7))

  const source = new ArrayBuffer(words * 4)
  let moved = new ArrayBuffer(0)
  fillWords(source, { valueOf() { moved = (source as any).transfer(); allocate(); return 7 } })
  console.log('transfers', words, source.byteLength, moved.byteLength / 4, count(moved, 7))
}
console.log(kept.length)
