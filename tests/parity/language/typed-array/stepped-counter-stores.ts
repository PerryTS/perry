// `buf[p++] = a[i] - b[i]` over every typed-array kind, with negative and
// fractional results, out-of-bounds stores, a buffer detached or resized
// in the middle of the loop: results must equal node's.
function sub(buf: any, p: number, a: Uint8Array, b: Uint8Array): number {
  const len = a.length;
  for (let i = 0; i < len; i++) buf[p++] = a[i] - b[i];
  return p;
}

function subHalf(buf: any, p: number, a: Uint8Array, b: Uint8Array): number {
  const len = a.length;
  for (let i = 0; i < len; i++) buf[p++] = (a[i] - b[i]) / 2;
  return p;
}

function subHook(buf: any, p: number, a: Uint8Array, hook: (i: number) => number): number {
  const len = a.length;
  for (let i = 0; i < len; i++) buf[p++] = a[i] - hook(i);
  return p;
}

const a = new Uint8Array([0, 1, 2, 128, 255, 10, 3, 200]);
const b = new Uint8Array([1, 0, 4, 0, 1, 255, 3, 100]);
const kinds: any[] = [Uint8Array, Int8Array, Uint8ClampedArray, Int16Array, Uint16Array,
  Int32Array, Uint32Array, Float32Array, Float64Array];
for (const K of kinds) {
  const t = new K(10);
  const r = sub(t, 1, a, b);
  const h = new K(10);
  const r2 = subHalf(h, 0, a, b);
  console.log(K.name, r, Array.from(t).join(","), r2, Array.from(h).join(","));
}
// Out of bounds: start near the end and past it; negative start.
for (const p of [6, 10, 100, -3]) {
  const t = new Uint8Array(10);
  console.log("oob", p, sub(t, p, a, b), t.join(","));
}
// Detached in the middle of the loop.
{
  const ab = new ArrayBuffer(10);
  const t = new Uint8Array(ab);
  const r = subHook(t, 0, a, (i) => {
    if (i === 3) (ab as any).transfer();
    return 1;
  });
  console.log("detached", r, t.length, t[0], t[5]);
}
// A resizable buffer shrunk, then grown, during the loop.
{
  const ab = new (ArrayBuffer as any)(10, { maxByteLength: 16 });
  const t = new Uint8Array(ab);
  const r = subHook(t, 0, a, (i) => {
    if (i === 2) ab.resize(4);
    if (i === 5) ab.resize(16);
    return 0;
  });
  console.log("resized", r, t.length, t.join(","));
}
// A view with an offset.
{
  const ab = new ArrayBuffer(16);
  const v = new Uint8Array(ab, 4, 6);
  console.log("view", sub(v, 0, a, b), new Uint8Array(ab).join(","));
}
