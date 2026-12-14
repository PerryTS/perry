// R-TA-I32-LEAF, R-TA-INT-CMP and R-NOPOLL-RANGE against receivers that
// change under the loop: an owner whose buffer is detached mid-loop, a view
// over a resizable ArrayBuffer shrunk mid-loop, and counted loops whose range
// leaves the receiver (start below 0, end past the length, fractional start).

function detachMid(): string {
  const a = new Uint8Array(8);
  const b = new Uint8Array(8);
  for (let i = 0; i < 8; i++) { a[i] = i + 1; b[i] = i + 1; }
  const r: string[] = [];
  let s = 0;
  for (let i = 0; i < 8; i++) {
    s = (s + (a[i] | 0)) | 0;
    r.push(String(a[i] === b[i]));
    if (i === 3) {
      const moved = a.buffer.transfer();
      r.push("len=" + a.length + "/" + new Uint8Array(moved).length);
    }
  }
  r.push(String(s), String(a[0] | 0), String(a[0] === undefined), String(a[0] === 0));
  return r.join(",");
}
console.log("detach", detachMid());

function resizeMid(): string {
  const buf = new ArrayBuffer(8, { maxByteLength: 16 });
  const v = new Int16Array(buf);
  const w = new Int16Array(4);
  for (let i = 0; i < 4; i++) { v[i] = -i - 1; w[i] = -i - 1; }
  const r: string[] = [];
  for (let i = 0; i < 4; i++) {
    r.push(String(v[i] | 0), String(v[i] === w[i]), String(v[i] >>> 0));
    if (i === 1) buf.resize(4);
  }
  buf.resize(12);
  r.push(String(v.length), String(v[5] | 0), String(v[5] === 0));
  return r.join(",");
}
console.log("resize", resizeMid());

function sumRange(a: Int32Array, start: number, end: number): number {
  let s = 0;
  for (let i = start; i < end; i++) s = (s + (a[i] | 0)) | 0;
  return s;
}
function countEq(a: Int32Array, b: Int32Array, start: number, end: number): number {
  let n = 0;
  for (let i = start; i < end; i++) { if (a[i] === b[i]) n++; }
  return n;
}
const A = new Int32Array(10);
const B = new Int32Array(10);
for (let i = 0; i < 10; i++) { A[i] = i * 1000 - 3; B[i] = i % 3 === 0 ? A[i] : 0; }
const ranges: [number, number][] = [[0, 10], [2, 7], [0, 11], [-1, 3], [8, 20], [0.5, 4], [-0, 3], [3, 2.5], [0, 9.5], [5, 5], [0, NaN], [-5, -1]];
for (const [lo, hi] of ranges) console.log("range", lo, hi, sumRange(A, lo, hi), countEq(A, B, lo, hi));

function negatives(): string {
  const a = new Uint16Array(4).fill(65535);
  const r: string[] = [];
  for (let i = -2; i < 2; i++) r.push(String(a[i] | 0), String(a[i] === 65535), String(a[i] > 0));
  return r.join(",");
}
console.log("neg", negatives());
