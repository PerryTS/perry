// `mask[~~(i / 32)] & (1 << (i % 32))` on a Uint32Array has its own inline
// read. The elements of a view live in its buffer; they used to be read right
// after the view's own header.
class Mask {
  mask: any;
  constructor(m: any) {
    this.mask = m;
  }
  has(index: any): number {
    const m: any = this.mask;
    return m[~~(index / 32)] & (1 << (index % 32));
  }
}
function has(mask: any, index: number): number {
  return mask[~~(index / 32)] & (1 << (index % 32));
}
function bits(m: any, n: number): string {
  const k = new Mask(m);
  let method = 0;
  let call = 0;
  let inline = 0;
  const mask: any = m;
  for (let i = 0; i < n; i++) {
    if (k.has(i) !== 0) method += i;
    if (has(m, i) !== 0) call += i;
    if ((mask[~~(i / 32)] & (1 << (i % 32))) !== 0) inline += i;
  }
  return method + " " + call + " " + inline;
}
function fill(b: any): any {
  const w = new Uint32Array(b);
  for (let i = 0; i < w.length; i++) w[i] = Math.imul(i + 1, 2654435761) >>> 0;
  return b;
}
const ab = fill(new ArrayBuffer(64));
const sab = fill(new SharedArrayBuffer(64));
console.log("owner", bits(new Uint32Array([5, 6, 0x80000007]), 128));
console.log("view", bits(new Uint32Array(ab), 512), bits(new Uint32Array(ab, 8, 3), 128));
console.log("shared view", bits(new Uint32Array(sab), 512), bits(new Uint32Array(sab, 8, 3), 128));
console.log("subarray", bits(new Uint32Array([1, 2, 3, 4]).subarray(1, 3), 96));
console.log("large", bits(new Uint32Array(1000).fill(0x80000013), 32000));
const moved = new Uint32Array(ab, 4);
console.log("before transfer", bits(moved, 96));
ab.transfer();
console.log("after transfer", bits(moved, 96));
console.log("other kinds", bits(new Int32Array([5, -6]), 96), bits(new Uint8Array([255, 7]), 96), bits([9, 12], 96));
