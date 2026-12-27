// `NativeMemory.fillU32` converts its value before it writes. The conversion can
// give the bytes of the view to another buffer, which the fill leaves alone.
// Node has no NativeMemory: the ReferenceError there selects a stand-in.
const fillWords = (view: Uint32Array, value: any) => {
  try {
    NativeMemory.fillU32(view, value)
  } catch (error) {
    if (!(error instanceof ReferenceError)) throw error
    const word = Number(value)
    if (view.length) view.fill(word)
  }
}
for (const words of [4, 8192]) {
  for (const offset of [0, 8]) {
    const source = new ArrayBuffer(words * 4)
    const view = new Uint32Array(source, offset)
    let moved = new ArrayBuffer(0)
    fillWords(view, { valueOf() { moved = (source as any).transfer(); return 7 } })
    const written = new Uint32Array(moved).filter((word) => word === 7).length
    console.log(words, offset, view.length, moved.byteLength / 4, written)
  }
}
