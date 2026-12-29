// `set` with a Buffer as the source: every element kind, ranges over the same
// memory in both directions, shared memory, a source that is empty or too long.
const show = (n: string, f: () => any) => { try { const v = f(); console.log(n, ArrayBuffer.isView(v) ? v.constructor.name + ":" + Array.from(v as any).join() : String(v)); } catch (e: any) { console.log(n, e.name, e.message); } };
const from = Buffer.from([0, 1, 127, 128, 200, 255]);
for (const kind of [Int8Array, Uint8Array, Uint8ClampedArray, Int16Array, Uint16Array, Int32Array, Uint32Array, Float32Array, Float64Array] as any[]) {
  show("whole", () => { const a = new kind(8); a.set(from, 1); return a; });
  show("part", () => { const a = new kind(3); a.set(from.subarray(3)); return a; });
}
for (const kind of [BigInt64Array, BigUint64Array] as any[]) show("bigint", () => { const a = new kind(8); a.set(from); return a; });
for (const [s, d] of [[0, 2], [2, 0], [1, 1], [0, 5]]) {
  show(`same memory ${s} ${d}`, () => {
    const m = new ArrayBuffer(8), a = new Uint8Array(m);
    for (let i = 0; i < 8; i++) a[i] = i + 1;
    a.set(Buffer.from(m, s, 3), d);
    return a;
  });
  show(`same memory ${s} ${d} as Int16Array`, () => {
    const m = new ArrayBuffer(16), a = new Uint8Array(m), w = new Int16Array(m);
    for (let i = 0; i < 16; i++) a[i] = i + 1;
    w.set(Buffer.from(m, s, 3), d);
    return w;
  });
}
show("shared source", () => { const m = new SharedArrayBuffer(4); new Uint8Array(m).fill(9); const a = new Uint8Array(6); a.set(Buffer.from(m), 1); return a; });
show("shared target", () => { const a = new Uint8Array(new SharedArrayBuffer(8)); a.set(from, 2); return a; });
show("empty at end", () => { const a = new Uint8Array(2); a.set(Buffer.alloc(0), 2); return a; });
show("too long", () => { const a = new Uint8Array(6); a.set(from, 1); return a; });
show("buffer into buffer", () => { const b = Buffer.alloc(8); b.set(from, 2); return b; });
