"use strict";
// R-TA-SITE-NULLISH-VIEW (F8): every tier a proven view-or-nullish site is
// taken from (R-TA-SITE-DECL), each reached with a view, with `undefined` and
// with `null`: the declared byte store and read (`d: Uint8Array`, `b: Buffer`),
// the int32 reads (`d[i] | 0`, an int32 chain, an int32 local), the store of a
// binding declared `K | undefined`, and `++` / `+=`. A view reads and stores;
// a nullish receiver throws the TypeError after the index and the value ran.
const log: string[] = [];
function k(i: number): number { log.push("k"); return i; }
function v(x: number): number { log.push("v"); return x; }

function u8Store(d: Uint8Array, i: number, x: number): void { d[k(i)] = v(x); }
function bufStore(b: Buffer, i: number, x: number): void { b[k(i)] = v(x); }
function u8StoreVal(d: Uint8Array, i: number, x: number): number { return (d[i] = x); }
function bufStoreVal(b: Buffer, i: number, x: number): number { return (b[i] = x); }
function u8Read(d: Uint8Array, i: number): number { return d[k(i)]; }
function bufRead(b: Buffer, i: number): number { return b[k(i)]; }
function u8Or(d: Uint8Array, i: number): number { return (d[i] | 0) + ((d[i + 1] | 0) << 8); }
function bufOr(b: Buffer, i: number): number { return (b[i] | 0) + ((b[i + 1] | 0) << 8); }
function u8Chain(d: Uint8Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s = (Math.imul(s, 31) + (d[i] & 255)) | 0;
  return s;
}
function bufChain(b: Buffer, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) s = (Math.imul(s, 31) + (b[i] & 255)) | 0;
  return s;
}
// A read the loop bound proves in range: the int32 sum takes it as a leaf.
function u8Sum(d: Uint8Array): number {
  let s = 0;
  for (let i = 0; i < d.length; i++) s = (s + d[i]) | 0;
  return s;
}
function bufSum(b: Buffer): number {
  let s = 0;
  for (let i = 0; i < b.length; i++) s = (s + b[i]) | 0;
  return s;
}
function u8Local(d: Uint8Array, i: number): number {
  const x: number = d[i] | 0;
  const y: number = (d[i + 1] << 4) ^ x;
  return (x + y) | 0;
}
function bufLocal(b: Buffer, i: number): number {
  const x: number = b[i] | 0;
  const y: number = (b[i + 1] << 4) ^ x;
  return (x + y) | 0;
}
function u8Cmp(d: Uint8Array, i: number): boolean { return d[i] === 7 || d[i + 1] > 200; }
function bufCmp(b: Buffer, i: number): boolean { return b[i] === 7 || b[i + 1] > 200; }
function u8Union(d: Uint8Array | undefined, i: number, x: number): number {
  d![i] = x;
  return d![i];
}
function bufUnion(b: Buffer | null, i: number, x: number): number {
  b![i] = x;
  return b![i];
}
function u8Inc(d: Uint8Array, i: number): number { d[i]++; d[i + 1] += 3; return ++d[i]; }
function bufInc(b: Buffer, i: number): number { b[i]++; b[i + 1] += 3; return ++b[i]; }
// Held: the binding's base and length stay in registers across the loop.
function u8Held(d: Uint8Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) { d[i] = (d[i] + i) & 255; s = (s + d[i]) | 0; }
  return s;
}
function bufHeld(b: Buffer, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) { b[i] = (b[i] + i) & 255; s = (s + b[i]) | 0; }
  return s;
}
// Unheld: a call that can collect stands between the accesses.
function u8Unheld(d: Uint8Array, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) { d[k(i)] = (d[i] | 0) + 1; s = (s + (d[i] | 0)) | 0; }
  return s;
}
function bufUnheld(b: Buffer, n: number): number {
  let s = 0;
  for (let i = 0; i < n; i++) { b[k(i)] = (b[i] | 0) + 1; s = (s + (b[i] | 0)) | 0; }
  return s;
}

function attempt(name: string, f: () => unknown): void {
  log.length = 0;
  try {
    console.log(name, "ok", String(f()), log.join(""));
  } catch (err: any) {
    console.log(name, err instanceof TypeError, err.constructor.name, err.message, log.join(""));
  }
}
const base = new Uint8Array(12);
for (let i = 0; i < 12; i++) base[i] = (i * 53 + 7) & 255;
const view = base.subarray(2, 10);
const bbase = new Uint8Array(12);
for (let i = 0; i < 12; i++) bbase[i] = (i * 91 + 3) & 255;
const bview = bbase.subarray(2, 10);
const u8s: (Uint8Array | undefined | null)[] = [view, undefined, null];
const bufs: (Uint8Array | undefined | null)[] = [bview, undefined, null];
for (let r = 0; r < 3; r++) {
  const d = u8s[r] as any;
  const b = bufs[r] as any;
  attempt("u8Store." + r, () => { u8Store(d, 0, 300); u8Store(d, 1, -1.5); u8Store(d, 99, 4); });
  attempt("bufStore." + r, () => { bufStore(b, 0, 300); bufStore(b, 1, -1.5); bufStore(b, 99, 4); });
  attempt("u8StoreVal." + r, () => u8StoreVal(d, 2, 513));
  attempt("bufStoreVal." + r, () => bufStoreVal(b, 2, 513));
  attempt("u8Read." + r, () => u8Read(d, 0) + "/" + u8Read(d, 7) + "/" + u8Read(d, 8) + "/" + u8Read(d, -1));
  attempt("bufRead." + r, () => bufRead(b, 0) + "/" + bufRead(b, 7) + "/" + bufRead(b, 8) + "/" + bufRead(b, -1));
  attempt("u8Or." + r, () => u8Or(d, 3) + "/" + u8Or(d, 7));
  attempt("bufOr." + r, () => bufOr(b, 3) + "/" + bufOr(b, 7));
  attempt("u8Chain." + r, () => u8Chain(d, 8) + "/" + u8Chain(d, 10) + "/" + u8Chain(d, 0));
  attempt("bufChain." + r, () => bufChain(b, 8) + "/" + bufChain(b, 10) + "/" + bufChain(b, 0));
  attempt("u8Sum." + r, () => u8Sum(d));
  attempt("bufSum." + r, () => bufSum(b));
  attempt("u8Local." + r, () => u8Local(d, 4) + "/" + u8Local(d, 7));
  attempt("bufLocal." + r, () => bufLocal(b, 4) + "/" + bufLocal(b, 7));
  attempt("u8Cmp." + r, () => u8Cmp(d, 0) + "/" + u8Cmp(d, 7));
  attempt("bufCmp." + r, () => bufCmp(b, 0) + "/" + bufCmp(b, 7));
  attempt("u8Union." + r, () => u8Union(d, 5, 259) + "/" + u8Union(d, 77, 1));
  attempt("bufUnion." + r, () => bufUnion(b, 5, 259) + "/" + bufUnion(b, 77, 1));
  attempt("u8Inc." + r, () => u8Inc(d, 5) + "/" + u8Inc(d, 7));
  attempt("bufInc." + r, () => bufInc(b, 5) + "/" + bufInc(b, 7));
  attempt("u8Held." + r, () => u8Held(d, 8) + "/" + u8Held(d, 0));
  attempt("bufHeld." + r, () => bufHeld(b, 8) + "/" + bufHeld(b, 0));
  attempt("u8Unheld." + r, () => u8Unheld(d, 8) + "/" + u8Unheld(d, 0));
  attempt("bufUnheld." + r, () => bufUnheld(b, 8) + "/" + bufUnheld(b, 0));
}
console.log(Array.from(base).join(","), Array.from(bbase).join(","));
