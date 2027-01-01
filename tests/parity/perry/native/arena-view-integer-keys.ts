// parity-node-argv: --import ./tests/fixtures/programs/fixtures/byte_scanning_native_oracle.mjs
// A view of a NativeArena under keys that are proven integers. The arena is
// disposed inside the loop: by the loop, by a function it calls, or by the
// getter or the valueOf of the stored value. The next access throws, for every
// element kind and every way to reach the bytes, and a new arena that took the
// freed memory stays as it was.
import { NativeArena } from "perry/native";

let turns = 0;
function report(name: string, run: () => string): void {
  turns = -1;
  let got = "";
  try { got = run(); } catch (e) { got = (e as Error).constructor.name; }
  console.log(name, got, "last turn " + turns);
}
let shared = NativeArena.alloc(64);
function stop(i: number): number { if (i === 2) shared.dispose(); return i; }

function loadInt8Array(n: number): string {
  const arena = NativeArena.alloc(64);
  const w = arena.view(Int8Array, 0, 8);
  let sum = 0;
  for (let i = 0; i < n; i++) { sum += w[i & 7]; turns = i; if (i === 2) arena.dispose(); }
  return "sum " + sum;
}
function storeInt8Array(n: number): string {
  const arena = NativeArena.alloc(64);
  const w = arena.view(Int8Array, 0, 8);
  for (let i = 0; i < n; i++) { w[i & 7] = i; turns = i; if (i === 2) arena.dispose(); }
  return "stored";
}
report("load Int8Array", () => loadInt8Array(6));
report("load Int8Array alive", () => loadInt8Array(2));
report("store Int8Array", () => storeInt8Array(6));
report("store Int8Array alive", () => storeInt8Array(2));
function loadUint8Array(n: number): string {
  const arena = NativeArena.alloc(64);
  const w = arena.view(Uint8Array, 0, 8);
  let sum = 0;
  for (let i = 0; i < n; i++) { sum += w[i & 7]; turns = i; if (i === 2) arena.dispose(); }
  return "sum " + sum;
}
function storeUint8Array(n: number): string {
  const arena = NativeArena.alloc(64);
  const w = arena.view(Uint8Array, 0, 8);
  for (let i = 0; i < n; i++) { w[i & 7] = i; turns = i; if (i === 2) arena.dispose(); }
  return "stored";
}
report("load Uint8Array", () => loadUint8Array(6));
report("load Uint8Array alive", () => loadUint8Array(2));
report("store Uint8Array", () => storeUint8Array(6));
report("store Uint8Array alive", () => storeUint8Array(2));
function loadUint8ClampedArray(n: number): string {
  const arena = NativeArena.alloc(64);
  const w = arena.view(Uint8ClampedArray, 0, 8);
  let sum = 0;
  for (let i = 0; i < n; i++) { sum += w[i & 7]; turns = i; if (i === 2) arena.dispose(); }
  return "sum " + sum;
}
function storeUint8ClampedArray(n: number): string {
  const arena = NativeArena.alloc(64);
  const w = arena.view(Uint8ClampedArray, 0, 8);
  for (let i = 0; i < n; i++) { w[i & 7] = i; turns = i; if (i === 2) arena.dispose(); }
  return "stored";
}
report("load Uint8ClampedArray", () => loadUint8ClampedArray(6));
report("load Uint8ClampedArray alive", () => loadUint8ClampedArray(2));
report("store Uint8ClampedArray", () => storeUint8ClampedArray(6));
report("store Uint8ClampedArray alive", () => storeUint8ClampedArray(2));
function loadInt16Array(n: number): string {
  const arena = NativeArena.alloc(64);
  const w = arena.view(Int16Array, 0, 8);
  let sum = 0;
  for (let i = 0; i < n; i++) { sum += w[i & 7]; turns = i; if (i === 2) arena.dispose(); }
  return "sum " + sum;
}
function storeInt16Array(n: number): string {
  const arena = NativeArena.alloc(64);
  const w = arena.view(Int16Array, 0, 8);
  for (let i = 0; i < n; i++) { w[i & 7] = i; turns = i; if (i === 2) arena.dispose(); }
  return "stored";
}
report("load Int16Array", () => loadInt16Array(6));
report("load Int16Array alive", () => loadInt16Array(2));
report("store Int16Array", () => storeInt16Array(6));
report("store Int16Array alive", () => storeInt16Array(2));
function loadUint16Array(n: number): string {
  const arena = NativeArena.alloc(64);
  const w = arena.view(Uint16Array, 0, 8);
  let sum = 0;
  for (let i = 0; i < n; i++) { sum += w[i & 7]; turns = i; if (i === 2) arena.dispose(); }
  return "sum " + sum;
}
function storeUint16Array(n: number): string {
  const arena = NativeArena.alloc(64);
  const w = arena.view(Uint16Array, 0, 8);
  for (let i = 0; i < n; i++) { w[i & 7] = i; turns = i; if (i === 2) arena.dispose(); }
  return "stored";
}
report("load Uint16Array", () => loadUint16Array(6));
report("load Uint16Array alive", () => loadUint16Array(2));
report("store Uint16Array", () => storeUint16Array(6));
report("store Uint16Array alive", () => storeUint16Array(2));
function loadInt32Array(n: number): string {
  const arena = NativeArena.alloc(64);
  const w = arena.view(Int32Array, 0, 8);
  let sum = 0;
  for (let i = 0; i < n; i++) { sum += w[i & 7]; turns = i; if (i === 2) arena.dispose(); }
  return "sum " + sum;
}
function storeInt32Array(n: number): string {
  const arena = NativeArena.alloc(64);
  const w = arena.view(Int32Array, 0, 8);
  for (let i = 0; i < n; i++) { w[i & 7] = i; turns = i; if (i === 2) arena.dispose(); }
  return "stored";
}
report("load Int32Array", () => loadInt32Array(6));
report("load Int32Array alive", () => loadInt32Array(2));
report("store Int32Array", () => storeInt32Array(6));
report("store Int32Array alive", () => storeInt32Array(2));
function loadUint32Array(n: number): string {
  const arena = NativeArena.alloc(64);
  const w = arena.view(Uint32Array, 0, 8);
  let sum = 0;
  for (let i = 0; i < n; i++) { sum += w[i & 7]; turns = i; if (i === 2) arena.dispose(); }
  return "sum " + sum;
}
function storeUint32Array(n: number): string {
  const arena = NativeArena.alloc(64);
  const w = arena.view(Uint32Array, 0, 8);
  for (let i = 0; i < n; i++) { w[i & 7] = i; turns = i; if (i === 2) arena.dispose(); }
  return "stored";
}
report("load Uint32Array", () => loadUint32Array(6));
report("load Uint32Array alive", () => loadUint32Array(2));
report("store Uint32Array", () => storeUint32Array(6));
report("store Uint32Array alive", () => storeUint32Array(2));
function loadFloat32Array(n: number): string {
  const arena = NativeArena.alloc(64);
  const w = arena.view(Float32Array, 0, 8);
  let sum = 0;
  for (let i = 0; i < n; i++) { sum += w[i & 7]; turns = i; if (i === 2) arena.dispose(); }
  return "sum " + sum;
}
function storeFloat32Array(n: number): string {
  const arena = NativeArena.alloc(64);
  const w = arena.view(Float32Array, 0, 8);
  for (let i = 0; i < n; i++) { w[i & 7] = i; turns = i; if (i === 2) arena.dispose(); }
  return "stored";
}
report("load Float32Array", () => loadFloat32Array(6));
report("load Float32Array alive", () => loadFloat32Array(2));
report("store Float32Array", () => storeFloat32Array(6));
report("store Float32Array alive", () => storeFloat32Array(2));
function loadFloat64Array(n: number): string {
  const arena = NativeArena.alloc(64);
  const w = arena.view(Float64Array, 0, 8);
  let sum = 0;
  for (let i = 0; i < n; i++) { sum += w[i & 7]; turns = i; if (i === 2) arena.dispose(); }
  return "sum " + sum;
}
function storeFloat64Array(n: number): string {
  const arena = NativeArena.alloc(64);
  const w = arena.view(Float64Array, 0, 8);
  for (let i = 0; i < n; i++) { w[i & 7] = i; turns = i; if (i === 2) arena.dispose(); }
  return "stored";
}
report("load Float64Array", () => loadFloat64Array(6));
report("load Float64Array alive", () => loadFloat64Array(2));
report("store Float64Array", () => storeFloat64Array(6));
report("store Float64Array alive", () => storeFloat64Array(2));

function callee(n: number): string {
  shared = NativeArena.alloc(64);
  const w = shared.view(Uint32Array, 0, 8);
  for (let i = 0; i < n; i++) { w[i & 7] = i; turns = i; stop(i); }
  return "stored";
}
function value(n: number): string {
  shared = NativeArena.alloc(64);
  const w = shared.view(Uint32Array, 0, 8);
  for (let i = 0; i < n; i++) { w[i & 7] = stop(i); turns = i; }
  return "stored";
}
function getter(n: number): string {
  shared = NativeArena.alloc(64);
  const w = shared.view(Float64Array, 0, 8);
  const o = { at: 0, get v(): number { return stop(this.at); } };
  for (let i = 0; i < n; i++) { o.at = i; w[i & 7] = o.v; turns = i; }
  return "stored";
}
function conversion(n: number): string {
  shared = NativeArena.alloc(64);
  const w = shared.view(Float64Array, 0, 8);
  const o: any = { at: 0, valueOf(): number { return stop(this.at); } };
  for (let i = 0; i < n; i++) { o.at = i; w[i & 7] = o; turns = i; }
  return "stored";
}
function straight(): string {
  shared = NativeArena.alloc(64);
  const w = shared.view(Uint32Array, 0, 8);
  w[1] = 5;
  turns = w[1];
  stop(2);
  return "read " + w[1];
}
function secondName(n: number): string {
  const arena = NativeArena.alloc(64);
  const w = arena.view(Uint32Array, 0, 8);
  const v = w;
  let sum = 0;
  for (let i = 0; i < n; i++) { v[i & 7] = i; sum += w[i & 7]; turns = i; if (i === 2) arena.dispose(); }
  return "sum " + sum;
}
function use(w: Uint32Array, end: () => void, n: number): string {
  let sum = 0;
  for (let i = 0; i < n; i++) { w[i & 7] = i; sum += w[i & 7]; turns = i; if (i === 2) end(); }
  return "sum " + sum;
}
function argument(n: number): string {
  const arena = NativeArena.alloc(64);
  return use(arena.view(Uint32Array, 0, 8), () => arena.dispose(), n);
}
function compound(n: number): string {
  const arena = NativeArena.alloc(64);
  const w = arena.view(Uint32Array, 0, 8);
  for (let i = 0; i < n; i++) { w[i & 7] += 1; turns = i; if (i === 2) arena.dispose(); }
  return "stored";
}
function remade(n: number): string {
  let arena = NativeArena.alloc(64);
  const w = arena.view(Uint32Array, 0, 8);
  let fresh = w;
  let got = "stored";
  try {
    for (let i = 0; i < n; i++) {
      w[i & 7] = 100 + i;
      turns = i;
      if (i === 2) { arena.dispose(); arena = NativeArena.alloc(64); fresh = arena.view(Uint32Array, 0, 8); }
    }
  } catch (e) { got = (e as Error).constructor.name; }
  for (let i = 0; i < 8; i++) got += " " + fresh[i];
  return got;
}
report("callee", () => callee(6));
report("value", () => value(6));
report("getter", () => getter(6));
report("valueOf", () => conversion(6));
report("straight", straight);
report("second name", () => secondName(6));
report("argument", () => argument(6));
report("compound", () => compound(6));
report("remade", () => remade(6));

function bulkFill(n: number): string {
  const arena = NativeArena.alloc(64);
  const w = arena.view(Uint32Array, 0, 8);
  for (let i = 0; i < n; i++) { NativeMemory.fillU32(w, 7); turns = i; if (i === 2) arena.dispose(); }
  return "filled " + w[7];
}
function bulkZero(n: number): string {
  const arena = NativeArena.alloc(64);
  const w = arena.view(Uint32Array, 0, 8);
  for (let i = 0; i < n; i++) { NativeMemory.fillU32(w, 0); turns = i; if (i === 2) arena.dispose(); }
  return "filled " + w[7];
}
function bulkCopy(n: number, first: boolean): string {
  const a = NativeArena.alloc(64), b = NativeArena.alloc(64);
  const w = a.view(Uint32Array, 0, 8), v = b.view(Uint32Array, 0, 8);
  v[7] = 9;
  for (let i = 0; i < n; i++) {
    NativeMemory.copy(w, v);
    turns = i;
    if (i === 2) { if (first) a.dispose(); else b.dispose(); }
  }
  return "copied " + w[7];
}
report("fillU32", () => bulkFill(6));
report("fillU32 alive", () => bulkFill(2));
report("fillU32 zero", () => bulkZero(6));
report("copy to", () => bulkCopy(6, true));
report("copy from", () => bulkCopy(6, false));
report("copy alive", () => bulkCopy(2, true));

function method(which: string): string {
  const arena = NativeArena.alloc(64);
  const w = arena.view(Uint32Array, 0, 8);
  const part = w.subarray(2, 4);
  let log = "";
  for (let i = 0; i < 4; i++) {
    if (which === "fill") w.fill(i);
    else if (which === "set") w.set([i, i], 1);
    else if (which === "subarray") log += w.subarray(1, 3).length + " ";
    else if (which === "length") log += w.length + "/" + part.length + " ";
    else { part[i & 1] = i; log += part[i & 1] + " "; }
    turns = i;
    if (i === 1) arena.dispose();
  }
  return log;
}
for (const which of ["fill", "set", "subarray", "length", "part"]) report(which, () => method(which));
