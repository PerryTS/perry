function show(view: any) {
  const values = Array.prototype.slice.call(view);
  const mapped = Array.prototype.map.call(view, (v: number) => v + 1);
  console.log(Array.prototype.join.call(view), values.length, mapped.join());
}
for (const C of [Uint8Array, Uint32Array, Float64Array] as any[]) {
  const size = C.BYTES_PER_ELEMENT;
  const buffer = new ArrayBuffer(4 * size, { maxByteLength: 8 * size });
  const view = new C(buffer);
  view.fill(1);
  buffer.resize(6 * size);
  show(view);
  const mapped = Array.prototype.map.call(view, (v: number, i: number) => {
    if (i === 0) buffer.resize(2 * size);
    return v + 1;
  });
  console.log(mapped.length, Object.keys(mapped).join(), mapped.join());
  show(view);
  const result = Array.prototype.slice.call(view, {
    valueOf() { buffer.resize(8 * size); return 0; }
  });
  console.log(result.length, result.join(), view.length);
}

const a = new Uint8Array([5, 4, 3]);
let hits = 0;
Object.defineProperty(a, "length", { get() { hits++; return "5"; } });
const r = Array.prototype.map.call(a, (v: number) => v + 1);
console.log(hits, r.length, Object.keys(r).join(), r.join());
