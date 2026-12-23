// R-TA-HOLD at read-modify-write sites: `x[k]++`, `x[k] op= v` and
// `x[k] = x[k] op v` take the binding's held length and base while a loop
// holds it. Each case changes the array between two accesses of one loop:
// a rebind, a transfer, a shrink and a grow of a length-tracking view, a
// callback that detaches between the read and the write of one statement,
// a zero length, keys that are no element.
const H = new Uint32Array(1024);
function histogram(buf: Uint8Array, from: number, end: number): number {
  let i = from;
  for (; i + 4 <= end; i += 4) {
    H[buf[i]]++;
    H[256 + buf[i + 1]]++;
    H[512 + buf[i + 2]]++;
    H[768 + buf[i + 3]]++;
  }
  for (; i < end; i++) H[buf[i]]++;
  let s = 0;
  for (let k = 0; k < 1024; k++) s = (s * 31 + H[k]) | 0;
  return s;
}
const bytes = new Uint8Array(4099);
for (let i = 0; i < bytes.length; i++) bytes[i] = (i * 7 + (i >> 3)) & 255;
console.log("histogram", histogram(bytes, 0, 4099), histogram(bytes, 5, 4000), histogram(bytes, 9, 9));
// Past the end: the key is `undefined`, the update reads and writes the property "undefined".
console.log("histogram past end", histogram(bytes, 4090, 4104), (H as any)["undefined"]);

function forms(n: number): string {
  const a = new Int32Array(64);
  const f = new Float64Array(64);
  const c = new Uint8ClampedArray(64);
  let s = 0;
  for (let i = 0; i < n; i++) {
    const j = i & 63;
    s = (s + a[j]++) | 0;
    s = (s + ++a[(j * 5) & 63]) | 0;
    s = (s - a[(j * 3) & 63]--) | 0;
    a[j] += i;
    a[(j + 1) & 63] = a[(j + 1) & 63] ^ (i * 3);
    a[(j + 2) & 63] -= 7;
    f[j] += 0.5;
    f[j]++;
    c[j] += 200;
    c[(j + 9) & 63]--;
  }
  let t = 0;
  for (let k = 0; k < 64; k++) t = (t * 31 + a[k] + c[k]) | 0;
  let u = 0;
  for (let k = 0; k < 64; k++) u += f[k];
  return s + " " + t + " " + u;
}
console.log("forms", forms(1000), forms(0), forms(1));

// Rebind inside a call of the loop: the update after it steps the new array.
let G: Int32Array = new Int32Array(64);
let flips = 0;
const poke: any = {
  valueOf(): number {
    flips++;
    const old = G;
    G = new Int32Array(64);
    for (let q = 0; q < 64; q++) G[q] = (old[q] * 3 + flips) | 0;
    return flips;
  },
};
function rebind(n: number, p: any): number {
  let s = 0;
  for (let i = 0; i < n; i++) {
    const j = i & 63;
    const v = i % 997 === 0 ? +p : i;
    G[(j * 5) & 63]++;
    G[(j * 3) & 63] += v;
    s = (s * 3 + G[j]) | 0;
  }
  return s;
}
let out = 0;
for (let r = 0; r < 3; r++) {
  out = (out * 31 + rebind(50000, poke)) | 0;
  for (let q = 0; q < 64; q++) out = (out + G[q]) | 0;
}
console.log("rebind", out, flips);

// The key rebinds the receiver: the reference was taken before the key ran.
let K: Int32Array = new Int32Array(8);
let swaps = 0;
function swapKey(i: number): number {
  if (i % 5 === 0) { swaps++; K = new Int32Array(8); K[7] = swaps; }
  return i & 7;
}
function keyOrder(n: number): string {
  let s = 0;
  const first = K;
  for (let i = 0; i < n; i++) {
    K[swapKey(i)]++;
    s = (s * 7 + K[swapKey(i + 1)]) | 0;
    K[swapKey(i + 2)] += 3;
  }
  let t = 0;
  for (let k = 0; k < 8; k++) t = (t * 31 + first[k]) | 0;
  for (let k = 0; k < 8; k++) t = (t * 31 + K[k]) | 0;
  return s + " " + t + " " + swaps;
}
console.log("key order", keyOrder(40));

// Transfer in a call of the loop: every later update misses.
function detach(n: number, at: number): string {
  const ab = new ArrayBuffer(64);
  const a: any = new Int32Array(ab);
  let s = 0, nan = 0;
  const p: any = { valueOf() { (ab as any).transfer(); return 1; } };
  for (let i = 0; i < n; i++) {
    const v = i === at ? +p : 0;
    const r = a[i & 15]++;
    if (r !== r) nan++; else s = (s + r + v) | 0;
    a[(i + 1) & 15] += 2;
  }
  return s + " " + nan + " " + a.length;
}
console.log("detach", detach(200, 77), detach(50, -1), detach(10, 0));

// The right operand detaches between the read and the write of one statement.
function detachBetween(n: number, at: number): string {
  const ab = new ArrayBuffer(32);
  const a: any = new Uint8Array(ab);
  let s = 0;
  let i = 0;
  const p: any = { valueOf() { if (i === at && ab.byteLength > 0) (ab as any).transfer(); return 3; } };
  for (; i < n; i++) {
    a[i & 31] = a[i & 31] + p;
    a[(i + 5) & 31] += p;
    const r = a[i & 31];
    s = (s * 3 + (r === undefined ? 1000 : r)) | 0;
  }
  return s + " " + a.length;
}
console.log("detach between", detachBetween(100, 40), detachBetween(100, -1));

// Length-tracking view of a resizable buffer: shrink, then grow.
function resize(n: number, shrinkAt: number, growAt: number): string {
  const ab = new (ArrayBuffer as any)(64, { maxByteLength: 256 });
  const u: any = new Uint8Array(ab);
  let s = 0, nan = 0;
  const p: any = { valueOf() { ab.resize(16); return 1; } };
  const g: any = { valueOf() { ab.resize(200); return 2; } };
  for (let i = 0; i < n; i++) {
    const v = i === shrinkAt ? +p : i === growAt ? +g : 0;
    const r = u[(i * 7) % 100]++;
    if (r !== r) nan++; else s = (s * 3 + r + v) | 0;
    u[(i * 3) & 63] += 5;
  }
  return s + " " + nan + " " + u.length + " " + ab.byteLength;
}
console.log("resize", resize(300, 40, 200), resize(100, -1, -1));

// A subarray view and its owner in one loop.
function views(n: number): string {
  const big = new Uint16Array(96);
  const v = big.subarray(8, 40);
  let s = 0;
  for (let i = 0; i < n; i++) {
    v[i & 31]++;
    v[(i * 3) & 31] += i;
    big[(i * 5) % 96]--;
    s = (s * 3 + v[(i + 1) & 31] + big[i % 96]) | 0;
  }
  return s + " " + v.length;
}
console.log("views", views(500));

// Zero length, and keys that are no element.
function empty(n: number): string {
  const z = new Uint8Array(0);
  const a = new Int16Array(4);
  let nan = 0, s = 0;
  for (let i = 0; i < n; i++) {
    const r = (z as any)[i & 3]++;
    if (r !== r) nan++;
    const q = (a as any)[(i & 7) - 2]++;
    if (q !== q) nan++; else s = (s + q) | 0;
    (a as any)[i / 2] += 1;
  }
  return nan + " " + s + " " + a.join(",") + " " + z.length + " " + Object.keys(z).length + " " + Object.keys(a).join(",");
}
console.log("empty", empty(40), empty(0));
