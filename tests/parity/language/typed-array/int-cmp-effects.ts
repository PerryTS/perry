// R-INT-CMP-U8: the compare's reads see the receiver as it is at each evaluation
// (detached, resized, replaced), and user code in a key runs exactly as often as in node.
function bits(v: boolean[]): string { let s = ""; for (const b of v) s += b ? "1" : "0"; return s; }
function cmp(a: Uint8Array, b: Uint8Array, i: number, j: number): string {
  return bits([a[i] < b[j], a[i] <= b[j], a[i] > b[j], a[i] >= b[j], a[i] === b[j], a[i] == b[j], a[i] !== b[j], a[i] != b[j]]);
}
// Detached.
const dbuf = new ArrayBuffer(8);
const da = new Uint8Array(dbuf); da.set([1, 2, 3, 4, 5, 6, 7, 8]);
const live = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]);
console.log("before", cmp(da, live, 0, 1), cmp(live, da, 2, 2), cmp(da, da, 3, 3));
dbuf.transfer();
console.log("detached", da.length, cmp(da, live, 0, 1), cmp(live, da, 2, 2), cmp(da, da, 3, 3));

// Resized under a length-tracking view, inside the loop that compares (the loop's receiver proof must not survive the call).
function scan(a: Uint8Array, b: Uint8Array, n: number, hook: (i: number) => void): string {
  let s = "";
  for (let i = 0; i < n; i++) {
    hook(i);
    if (a[i] <= b[i + 1]) s += "L"; else s += "g";
    if (a[i + 1] === b[i]) s += "E"; else s += "n";
    s += a[i] !== a[i + 1] ? "D" : "s";
  }
  return s;
}
const rbuf = new ArrayBuffer(12, { maxByteLength: 16 });
const tracking = new Uint8Array(rbuf);
tracking.set([1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6]);
const fixed = new Uint8Array(rbuf, 0, 8);
console.log("resize", scan(tracking, live, 12, (i) => {
  if (i === 3) rbuf.resize(6);
  if (i === 7) rbuf.resize(16);
  if (i === 9) tracking[10] = 200;
}), tracking.length);
rbuf.resize(12); tracking.set([1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6]);
console.log("fixed view", scan(fixed, tracking, 10, (i) => {
  if (i === 2) rbuf.resize(4);   // the fixed-length view goes out of bounds: length 0
  if (i === 5) rbuf.resize(16);
}), fixed.length);
const tbuf = new ArrayBuffer(8); const ta = new Uint8Array(tbuf); ta.set([9, 8, 7, 6, 5, 4, 3, 2]);
console.log("detach in loop", scan(ta, ta, 7, (i) => { if (i === 4) tbuf.transfer(); }), ta.length);

// The binding is a module `let` that a call inside the loop replaces.
let cur: Uint8Array = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]);
function swapScan(n: number, hook: (i: number) => void): string {
  let s = "";
  for (let i = 0; i < n; i++) { hook(i); s += cur[i] < cur[i + 1] ? "<" : cur[i] === cur[i + 1] ? "=" : "x"; }
  return s;
}
console.log("rebind", swapScan(8, (i) => {
  if (i === 2) cur = new Uint8Array([9, 9, 9, 9, 1]);
  if (i === 5) cur = [1, "2", 3, 4, 5, 6, 6] as any;
}));

// Keys that run user code: each compare evaluates each key once, in order.
let log: string[] = [];
function key(name: string, v: number): any { return { valueOf() { log.push(name); return v; } }; }
function sumKeys(a: Uint8Array, b: Uint8Array, p: number, q: number, k: number): string {
  return bits([a[p + k] < b[q + k], a[p + k] === b[q + k], a[p - k] >= b[q - k]]);
}
console.log("valueOf", sumKeys(live, live, key("p", 1), key("q", 2), key("k", 1)), log.join(""));
log = [];
console.log("valueOf oob", sumKeys(live, live, key("p", 7), key("q", 9), key("k", 3)), log.join(""));
const holder = { n: 0, get k(): number { log.push("g" + this.n); return this.n++; } };
function getterKeys(a: Uint8Array, b: Uint8Array, o: { k: number }): string {
  return bits([a[o.k] < b[o.k], a[o.k] === b[o.k], a[o.k + 1] !== b[o.k - 1], a[o.k] >= b[20 + o.k]]);
}
log = [];
console.log("getter", getterKeys(live, live, holder), log.join(","));
// A key evaluation that changes the receiver of the other read.
let state = new Uint8Array([10, 20, 30, 40]);
function sideKey(a: Uint8Array, i: number): string {
  const bump = (): number => { state = new Uint8Array([99, 98, 97, 96]); a[1] = 0; return 1; };
  return bits([a[i] < state[bump()], a[bump()] === state[i], state[i] > a[i]]);
}
console.log("side", sideKey(state, 1), sideKey(state, 2));
// A string key and a boxed-number key through `any`.
function anyKeys(a: Uint8Array, i: any, j: any): string { return bits([a[i] < a[j], a[i] === a[j], a[i] <= a[j]]); }
console.log("any", anyKeys(live, "1", 2), anyKeys(live, new Number(3), "2"), anyKeys(live, "x", "x"), anyKeys(live, "length", 7), anyKeys(live, null, undefined));
