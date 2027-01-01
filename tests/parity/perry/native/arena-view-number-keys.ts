// parity-node-argv: --import ./tests/fixtures/programs/fixtures/byte_scanning_native_oracle.mjs
// A view of a NativeArena under keys that are Numbers but not proven integers
// (`(i * 4) / 4`), for every element kind: in bounds, out of bounds, negative,
// fractional, NaN and -0, with values the element type converts. Then the
// arena is disposed inside a loop: each later read and store throws, also out
// of bounds.
import { NativeArena } from "perry/native";

function show(v: unknown): string {
  return Object.is(v, -0) ? "-0" : String(v);
}

function probeInt8Array(n: number): void {
  const arena = NativeArena.alloc(128);
  const w = arena.view(Int8Array, 16, 8);
  const out: string[] = [];
  for (let i = -2; i < n; i++) {
    const k: number = (i * 4) / 4;
    w[k] = i * 37.5;
    out.push(show(w[k]));
  }
  const half = n / 4 - 2, nan = (n - n) / (n - n), zero = (n - n) * -1;
  w[half] = 1; w[nan] = 2; w[zero] = -3;
  out.push(show(w[half]), show(w[nan]), show(w[zero]));
  const five = (n * 5) / n;
  let calls = 0;
  const values: any[] = [undefined, NaN, 2 ** 31, 2 ** 32 + 5, "7", true, { valueOf() { calls++; return 9; } }];
  for (const v of values) {
    w[five] = v;
    out.push(show(w[five]));
  }
  const last = (w[five] = -1.5);
  out.push(show(last), show(w[five]), "calls=" + calls);
  for (let i = 0; i < n; i += 3) {
    const k: number = (i * 4) / 4;
    let got = "";
    try { got = show(w[k]); } catch (e) { got = (e as Error).constructor.name; }
    try { w[k] = i; got += "/stored"; } catch (e) { got += "/" + (e as Error).constructor.name; }
    out.push(got);
    if (i === 3) arena.dispose();
  }
  console.log("Int8Array", out.join(" "));
}
probeInt8Array(12);

function probeUint8Array(n: number): void {
  const arena = NativeArena.alloc(128);
  const w = arena.view(Uint8Array, 16, 8);
  const out: string[] = [];
  for (let i = -2; i < n; i++) {
    const k: number = (i * 4) / 4;
    w[k] = i * 37.5;
    out.push(show(w[k]));
  }
  const half = n / 4 - 2, nan = (n - n) / (n - n), zero = (n - n) * -1;
  w[half] = 1; w[nan] = 2; w[zero] = -3;
  out.push(show(w[half]), show(w[nan]), show(w[zero]));
  const five = (n * 5) / n;
  let calls = 0;
  const values: any[] = [undefined, NaN, 2 ** 31, 2 ** 32 + 5, "7", true, { valueOf() { calls++; return 9; } }];
  for (const v of values) {
    w[five] = v;
    out.push(show(w[five]));
  }
  const last = (w[five] = -1.5);
  out.push(show(last), show(w[five]), "calls=" + calls);
  for (let i = 0; i < n; i += 3) {
    const k: number = (i * 4) / 4;
    let got = "";
    try { got = show(w[k]); } catch (e) { got = (e as Error).constructor.name; }
    try { w[k] = i; got += "/stored"; } catch (e) { got += "/" + (e as Error).constructor.name; }
    out.push(got);
    if (i === 3) arena.dispose();
  }
  console.log("Uint8Array", out.join(" "));
}
probeUint8Array(12);

function probeUint8ClampedArray(n: number): void {
  const arena = NativeArena.alloc(128);
  const w = arena.view(Uint8ClampedArray, 16, 8);
  const out: string[] = [];
  for (let i = -2; i < n; i++) {
    const k: number = (i * 4) / 4;
    w[k] = i * 37.5;
    out.push(show(w[k]));
  }
  const half = n / 4 - 2, nan = (n - n) / (n - n), zero = (n - n) * -1;
  w[half] = 1; w[nan] = 2; w[zero] = -3;
  out.push(show(w[half]), show(w[nan]), show(w[zero]));
  const five = (n * 5) / n;
  let calls = 0;
  const values: any[] = [undefined, NaN, 2 ** 31, 2 ** 32 + 5, "7", true, { valueOf() { calls++; return 9; } }];
  for (const v of values) {
    w[five] = v;
    out.push(show(w[five]));
  }
  const last = (w[five] = -1.5);
  out.push(show(last), show(w[five]), "calls=" + calls);
  for (let i = 0; i < n; i += 3) {
    const k: number = (i * 4) / 4;
    let got = "";
    try { got = show(w[k]); } catch (e) { got = (e as Error).constructor.name; }
    try { w[k] = i; got += "/stored"; } catch (e) { got += "/" + (e as Error).constructor.name; }
    out.push(got);
    if (i === 3) arena.dispose();
  }
  console.log("Uint8ClampedArray", out.join(" "));
}
probeUint8ClampedArray(12);

function probeInt16Array(n: number): void {
  const arena = NativeArena.alloc(128);
  const w = arena.view(Int16Array, 16, 8);
  const out: string[] = [];
  for (let i = -2; i < n; i++) {
    const k: number = (i * 4) / 4;
    w[k] = i * 37.5;
    out.push(show(w[k]));
  }
  const half = n / 4 - 2, nan = (n - n) / (n - n), zero = (n - n) * -1;
  w[half] = 1; w[nan] = 2; w[zero] = -3;
  out.push(show(w[half]), show(w[nan]), show(w[zero]));
  const five = (n * 5) / n;
  let calls = 0;
  const values: any[] = [undefined, NaN, 2 ** 31, 2 ** 32 + 5, "7", true, { valueOf() { calls++; return 9; } }];
  for (const v of values) {
    w[five] = v;
    out.push(show(w[five]));
  }
  const last = (w[five] = -1.5);
  out.push(show(last), show(w[five]), "calls=" + calls);
  for (let i = 0; i < n; i += 3) {
    const k: number = (i * 4) / 4;
    let got = "";
    try { got = show(w[k]); } catch (e) { got = (e as Error).constructor.name; }
    try { w[k] = i; got += "/stored"; } catch (e) { got += "/" + (e as Error).constructor.name; }
    out.push(got);
    if (i === 3) arena.dispose();
  }
  console.log("Int16Array", out.join(" "));
}
probeInt16Array(12);

function probeUint16Array(n: number): void {
  const arena = NativeArena.alloc(128);
  const w = arena.view(Uint16Array, 16, 8);
  const out: string[] = [];
  for (let i = -2; i < n; i++) {
    const k: number = (i * 4) / 4;
    w[k] = i * 37.5;
    out.push(show(w[k]));
  }
  const half = n / 4 - 2, nan = (n - n) / (n - n), zero = (n - n) * -1;
  w[half] = 1; w[nan] = 2; w[zero] = -3;
  out.push(show(w[half]), show(w[nan]), show(w[zero]));
  const five = (n * 5) / n;
  let calls = 0;
  const values: any[] = [undefined, NaN, 2 ** 31, 2 ** 32 + 5, "7", true, { valueOf() { calls++; return 9; } }];
  for (const v of values) {
    w[five] = v;
    out.push(show(w[five]));
  }
  const last = (w[five] = -1.5);
  out.push(show(last), show(w[five]), "calls=" + calls);
  for (let i = 0; i < n; i += 3) {
    const k: number = (i * 4) / 4;
    let got = "";
    try { got = show(w[k]); } catch (e) { got = (e as Error).constructor.name; }
    try { w[k] = i; got += "/stored"; } catch (e) { got += "/" + (e as Error).constructor.name; }
    out.push(got);
    if (i === 3) arena.dispose();
  }
  console.log("Uint16Array", out.join(" "));
}
probeUint16Array(12);

function probeInt32Array(n: number): void {
  const arena = NativeArena.alloc(128);
  const w = arena.view(Int32Array, 16, 8);
  const out: string[] = [];
  for (let i = -2; i < n; i++) {
    const k: number = (i * 4) / 4;
    w[k] = i * 37.5;
    out.push(show(w[k]));
  }
  const half = n / 4 - 2, nan = (n - n) / (n - n), zero = (n - n) * -1;
  w[half] = 1; w[nan] = 2; w[zero] = -3;
  out.push(show(w[half]), show(w[nan]), show(w[zero]));
  const five = (n * 5) / n;
  let calls = 0;
  const values: any[] = [undefined, NaN, 2 ** 31, 2 ** 32 + 5, "7", true, { valueOf() { calls++; return 9; } }];
  for (const v of values) {
    w[five] = v;
    out.push(show(w[five]));
  }
  const last = (w[five] = -1.5);
  out.push(show(last), show(w[five]), "calls=" + calls);
  for (let i = 0; i < n; i += 3) {
    const k: number = (i * 4) / 4;
    let got = "";
    try { got = show(w[k]); } catch (e) { got = (e as Error).constructor.name; }
    try { w[k] = i; got += "/stored"; } catch (e) { got += "/" + (e as Error).constructor.name; }
    out.push(got);
    if (i === 3) arena.dispose();
  }
  console.log("Int32Array", out.join(" "));
}
probeInt32Array(12);

function probeUint32Array(n: number): void {
  const arena = NativeArena.alloc(128);
  const w = arena.view(Uint32Array, 16, 8);
  const out: string[] = [];
  for (let i = -2; i < n; i++) {
    const k: number = (i * 4) / 4;
    w[k] = i * 37.5;
    out.push(show(w[k]));
  }
  const half = n / 4 - 2, nan = (n - n) / (n - n), zero = (n - n) * -1;
  w[half] = 1; w[nan] = 2; w[zero] = -3;
  out.push(show(w[half]), show(w[nan]), show(w[zero]));
  const five = (n * 5) / n;
  let calls = 0;
  const values: any[] = [undefined, NaN, 2 ** 31, 2 ** 32 + 5, "7", true, { valueOf() { calls++; return 9; } }];
  for (const v of values) {
    w[five] = v;
    out.push(show(w[five]));
  }
  const last = (w[five] = -1.5);
  out.push(show(last), show(w[five]), "calls=" + calls);
  for (let i = 0; i < n; i += 3) {
    const k: number = (i * 4) / 4;
    let got = "";
    try { got = show(w[k]); } catch (e) { got = (e as Error).constructor.name; }
    try { w[k] = i; got += "/stored"; } catch (e) { got += "/" + (e as Error).constructor.name; }
    out.push(got);
    if (i === 3) arena.dispose();
  }
  console.log("Uint32Array", out.join(" "));
}
probeUint32Array(12);

function probeFloat32Array(n: number): void {
  const arena = NativeArena.alloc(128);
  const w = arena.view(Float32Array, 16, 8);
  const out: string[] = [];
  for (let i = -2; i < n; i++) {
    const k: number = (i * 4) / 4;
    w[k] = i * 37.5;
    out.push(show(w[k]));
  }
  const half = n / 4 - 2, nan = (n - n) / (n - n), zero = (n - n) * -1;
  w[half] = 1; w[nan] = 2; w[zero] = -3;
  out.push(show(w[half]), show(w[nan]), show(w[zero]));
  const five = (n * 5) / n;
  let calls = 0;
  const values: any[] = [undefined, NaN, 2 ** 31, 2 ** 32 + 5, "7", true, { valueOf() { calls++; return 9; } }];
  for (const v of values) {
    w[five] = v;
    out.push(show(w[five]));
  }
  const last = (w[five] = -1.5);
  out.push(show(last), show(w[five]), "calls=" + calls);
  for (let i = 0; i < n; i += 3) {
    const k: number = (i * 4) / 4;
    let got = "";
    try { got = show(w[k]); } catch (e) { got = (e as Error).constructor.name; }
    try { w[k] = i; got += "/stored"; } catch (e) { got += "/" + (e as Error).constructor.name; }
    out.push(got);
    if (i === 3) arena.dispose();
  }
  console.log("Float32Array", out.join(" "));
}
probeFloat32Array(12);

function probeFloat64Array(n: number): void {
  const arena = NativeArena.alloc(128);
  const w = arena.view(Float64Array, 16, 8);
  const out: string[] = [];
  for (let i = -2; i < n; i++) {
    const k: number = (i * 4) / 4;
    w[k] = i * 37.5;
    out.push(show(w[k]));
  }
  const half = n / 4 - 2, nan = (n - n) / (n - n), zero = (n - n) * -1;
  w[half] = 1; w[nan] = 2; w[zero] = -3;
  out.push(show(w[half]), show(w[nan]), show(w[zero]));
  const five = (n * 5) / n;
  let calls = 0;
  const values: any[] = [undefined, NaN, 2 ** 31, 2 ** 32 + 5, "7", true, { valueOf() { calls++; return 9; } }];
  for (const v of values) {
    w[five] = v;
    out.push(show(w[five]));
  }
  const last = (w[five] = -1.5);
  out.push(show(last), show(w[five]), "calls=" + calls);
  for (let i = 0; i < n; i += 3) {
    const k: number = (i * 4) / 4;
    let got = "";
    try { got = show(w[k]); } catch (e) { got = (e as Error).constructor.name; }
    try { w[k] = i; got += "/stored"; } catch (e) { got += "/" + (e as Error).constructor.name; }
    out.push(got);
    if (i === 3) arena.dispose();
  }
  console.log("Float64Array", out.join(" "));
}
probeFloat64Array(12);
