// parity-env: PERRY_GC_MOVING_LOOP_POLLS=1 PERRY_GC_SCHEDULE_SEED=1 PERRY_GC_SCHEDULE_RATE=1 PERRY_GC_SCHEDULE_ALLOC_KB=0 PERRY_GC_PROTECT_FROMSPACE=1 PERRY_GC_VERIFY_EVACUATION=1
// `NativeMemory.fillU32` reads its view again after the conversion of the value.
// The conversion collects at its allocations while only the call holds the view.
// Node has no NativeMemory: the ReferenceError there selects a stand-in.
const fillWords = (buffer: ArrayBuffer, value: any) => {
  try {
    NativeMemory.fillU32(new Uint32Array(buffer), value)
  } catch (error) {
    if (!(error instanceof ReferenceError)) throw error
    new Uint32Array(buffer).fill(value)
  }
}
const kept: unknown[] = []
for (const words of [4, 8192]) {
  const buffer = new ArrayBuffer(words * 4)
  fillWords(buffer, {
    valueOf() {
      for (let i = 0; i < 50; i++) kept.push({ index: i, text: `item ${i}`, list: [i, i + 1] })
      return 7
    },
  })
  console.log(words, new Uint32Array(buffer).filter((word) => word === 7).length, kept.length)
}
console.log(JSON.stringify(kept[99]))
