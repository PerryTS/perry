// R-UNBORN-CALL sabotage twin: only a declared data METHOD is answered from
// an unborn chain. A declared accessor (byteLength, buffer, byteOffset), read-only
// data (BYTES_PER_ELEMENT) and constructor are read as values and called, so
// each call below throws a TypeError exactly as with the chain born.
const calls: Array<[string, (t: any) => unknown]> = [
  ["byteLength", (t) => t.byteLength()],
  ["buffer", (t) => t.buffer()],
  ["byteOffset", (t) => t.byteOffset()],
  ["BYTES_PER_ELEMENT", (t) => t.BYTES_PER_ELEMENT()],
  ["constructor", (t) => t.constructor(2)],
];
const kinds: any[] = [Uint32Array, Float32Array, Int16Array, BigUint64Array, Uint8Array];
for (let i = 0; i < calls.length; i++) {
  const [name, call] = calls[i];
  const ta = new kinds[i](2);
  try {
    const v = call(ta);
    console.log(name, "no throw", typeof v);
  } catch (e) {
    console.log(name, "threw", e instanceof TypeError);
  }
}
console.log(new Uint32Array(3).byteLength, new Float32Array(2).length);
