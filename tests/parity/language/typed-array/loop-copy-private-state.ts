// A loop's call-free copy leaves for the ordinary loop in the middle of the
// loop (a compare that needs a conversion, an out-of-bounds read). The ordinary
// loop must resume with every binding as the last whole iteration left it,
// also one that the copy kept in a register: a Number held in an `any`
// binding, a counter, and the int32 shadow of an element that read
// `undefined`.
const zero: any = JSON.parse("0");

function toggles(u: Uint8Array, n: number, z: any, key: any): any {
  let h: any = z;
  for (let i = 0; i < n; i++) h = (u[i] > 5 && u[i] == key) ? (h ^ 1) : (h + 3);
  return h;
}
function hash(u: Uint8Array, n: number, z: any): any {
  let h: any = z;
  for (let i = 0; i < n; i++) { const b = u[i]; h = (h ^ b) + 1; }
  return h;
}
function hashIf(u: Uint8Array, n: number, z: any, key: any): any {
  let h: any = z;
  for (let i = 0; i < n; i++) { const b = u[i]; if (u[i] > 5 && u[i] == key) h = h ^ 1; else h = (h ^ b) + 1; }
  return h;
}
function bisectHi(u: Uint8Array, hi: any, key: any): string {
  let lo = 0;
  while (lo < hi) {
    const m = (lo + hi) >>> 1;
    if ((hi & 1) === 7 || (u[m] > 5 && u[m] == key) || u[m] < 3) lo = m + 1; else hi = m;
  }
  return lo + "/" + hi;
}
function bisectLo(u: Uint8Array, lo: any, n: number, key: any): string {
  let hi = n | 0;
  while (lo < hi) {
    const m = (lo + hi) >>> 1;
    if ((lo & 1) === 7 || (u[m] > 5 && u[m] == key) || u[m] < 3) lo = m + 1; else hi = m;
  }
  return lo + "/" + hi;
}
function phases(u: Uint8Array, n: number, z: any): string {
  let i: any = z; let hit: any = false;
  while (i < n) {
    if (hit === false && i === 2) hit = "a";
    else if (hit === "a" && i === 4) hit = "b";
    else if (hit === "b" && i === 2) hit = "restarted";
    else if (u[i & 255] === 77) return "no";
    else i = i + 1;
  }
  return i + ":" + hit;
}
function reassigned(u: Int32Array, i: number, j: number): string {
  let b = u[0]; let x = b ^ 3;
  b = u[i]; x = x * 2 + (b ^ 5);
  b = u[j];
  return x + ":" + (b ^ 7) + ":" + (b >>> 1) + ":" + (b | 0);
}

const u = new Uint8Array(100);
for (let i = 0; i < 100; i++) u[i] = (i * 7) % 11;
const keys: any[] = [5, "5", "6", "8", "9", { valueOf() { return 7; } }, NaN, undefined];
for (const n of [0, 3, 5, 20, 41, 100, 107]) {
  for (const k of keys) {
    console.log(n, String(k), toggles(u, n, zero, k), hashIf(u, n, zero, k), bisectHi(u, n + zero, k), bisectLo(u, zero, n, k));
  }
  console.log(n, hash(u, n, zero), phases(u, n, zero));
}
console.log(phases(u, 300000, zero));
const s = new Int32Array([-5, 1 << 30, -2147483648]);
for (const [i, j] of [[0, 1], [1, 2], [2, 3], [3, 0], [-1, 9]]) console.log(reassigned(s, i + zero, j + zero));
