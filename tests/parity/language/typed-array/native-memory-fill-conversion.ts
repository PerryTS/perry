// `NativeMemory.fillU32` converts its value before it writes. The conversion can
// collect garbage, or give the bytes of the view to another buffer.
// Node has no NativeMemory: `fill` stands in for it there.
if (!('NativeMemory' in globalThis)) {
  ;(globalThis as any).NativeMemory = {
    fillU32(view: Uint32Array, value: any) {
      const word = Number(value)
      if (view.length) view.fill(word)
    },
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
  // Only the call holds the view.
  const buffer = new ArrayBuffer(words * 4)
  NativeMemory.fillU32(new Uint32Array(buffer), { valueOf() { allocate(); return 7 } } as any)
  console.log('collects', words, count(buffer, 7))

  // The view holds its own words.
  const own = new Uint32Array(words)
  NativeMemory.fillU32(own, { valueOf() { allocate(); return 9 } } as any)
  console.log('collects, own words', words, count(own.buffer as ArrayBuffer, 9))

  const source = new ArrayBuffer(words * 4)
  const view = new Uint32Array(source)
  let moved = new ArrayBuffer(0)
  NativeMemory.fillU32(view, { valueOf() { moved = (source as any).transfer(); allocate(); return 7 } } as any)
  console.log('transfers', words, view.length, moved.byteLength / 4, count(moved, 7))
}
console.log(kept.length)
