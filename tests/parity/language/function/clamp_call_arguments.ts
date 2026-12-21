// clamp helpers on every kind of argument
function u8(v: number): number { if (v < 0) return 0; if (v > 255) return 255; return v | 0; }
function u8any(v: any) { if (v < 0) return 0; if (v > 255) return 255; return v | 0; }
function mask(v: number): number { if (v < 0) return 0; if (v > 255) return 255; return v & 15; }
function seven(v: number): number { if (v < 0) return 0; if (v > 255) return 255; return 7; }
function clamp(v: number, lo: number, hi: number): number { if (v < lo) return lo; if (v > hi) return hi; return v; }
function id(x: number): number { return x; }
function id0(x: number): number { return x | 0; }
const t = (f: () => any): any => { try { const r = f(); return typeof r + ":" + (Object.is(r, -0) ? "-0" : String(r)); } catch (e) { return (e as Error).name; } };
const nums = [Infinity, -Infinity, NaN, -0, 0, 0.5, -0.5, 254.5, 255, 255.5, 256, 2147483648, 4294967301, -2147483649, 1e300, -1e300, 12.9, 4294967295];
for (const n of nums) console.log(String(n), t(() => u8(n)), t(() => u8any(n)), t(() => mask(n)), t(() => seven(n)), t(() => clamp(n, 0, 255)), t(() => id(n)), t(() => id0(n)));
console.log(u8(Infinity), u8(-Infinity), u8(NaN), u8(-0), u8(1 / 0), u8(2 ** 31), u8(2 ** 32 + 5), u8(1e300), u8(0.1 + 254.8), u8(-1), u8(77));
const box: any[] = [undefined, null, "7", "300", "x", "", 6n, 300n, -5n, true, [9], {}, "-3", Symbol.iterator];
for (const b of box) console.log(typeof b, t(() => u8(b)), t(() => u8any(b)), t(() => mask(b)), t(() => seven(b)), t(() => clamp(b, 0, 9)), t(() => id0(b)), t(() => u8(b) + 1), t(() => u8(b) | 0));
console.log(t(() => (u8 as any)()), t(() => (clamp as any)()), t(() => (clamp as any)(3)), t(() => (clamp as any)(3, 5)), t(() => (id as any)()), t(() => (id0 as any)()), t(() => (u8 as any)(5, 6)));
let runs = 0;
const obj: any = { valueOf() { runs++; return 400 - runs; } };
console.log(u8(obj), runs, u8any(obj), runs); const obj2: any = { valueOf() { runs++; return 12.7; } }; runs = 0;
console.log(u8(obj2), runs, clamp(obj2, 0, 100) === obj2, runs);
// order of evaluation, one evaluation
let log = ""; const s = (k: string, v: number): number => { log += k; return v; };
console.log(u8(s("a", 300)), clamp(s("v", 5), s("l", 1), s("h", 3)), log);
// int arguments that leave int32
function big(a: number, b: number): string {
  let r = "";
  for (let i = 2147483640; i < 2147483647; i += 3) { r += u8(i + i) + "," + clamp(i + i, 0, 1000) + "," + u8(i * 3) + "," + u8(i - 2147483643) + ";"; }
  const x = a | 0, y = b | 0, z = a >>> 0;
  return r + [u8(x + y), u8(x * y), u8(x - y), u8(z), u8(a >>> 1), u8(-x), clamp(x + y, -5, 5), clamp(x * y, -5, 5), clamp(z, 0, 9), clamp(x, y, z), id(x + y), id0(x + y)].join();
}
console.log(big(2147483647, 5)); console.log(big(-2147483648, -7)); console.log(big(-1, 0)); console.log(big(3, 4));
// lo above hi, -0
function order(a: number, b: number, c: number): string { let r = ""; for (let i = a | 0; i < 6; i++) r += clamp(i, b | 0, c | 0) + " "; return r; }
console.log(order(0, 5, 3), order(0, 2, 4), clamp(1, 5, 3), clamp(9, 5, 3), clamp(4, 5, 3));
function nz(a: number, b: number): string { const x = a | 0, y = b | 0; return [1 / clamp(x * y, -5, 5), 1 / clamp(x, y, 9), 1 / clamp(-x, -5, 5), 1 / u8(x * y), 1 / u8(-x)].join(); }
console.log(nz(0, -3), nz(3, 0));
// locals and indexes fed by the helpers
function locals(a: any, f: number): string {
  let h = 0, k = 0, q = 0; const arr = [10, 20, 30, 40]; let out = "";
  for (let i = 0; i < 3; i++) { h = u8(a); k = clamp(f, 0, 3); q = id0(f); out += h + "/" + k + "/" + q + "/" + arr[clamp(f, 0, 3)] + "/" + arr[u8(f)] + " "; }
  return out;
}
console.log(locals(Infinity, 1.5), locals("9", 2), locals(3e9, NaN), locals(-1, 1e10), t(() => locals(6n, 1)));
const bytes = new Uint8Array(6), fl = new Float64Array([1e10, -3, NaN, 100.7, Infinity, 255.4]);
for (let i = 0; i < 6; i++) bytes[i] = u8(fl[i]); console.log(bytes.join());
for (let i = 0; i < 8; i++) bytes[i % 6] = u8(fl[i] * 2 - 1); console.log(bytes.join());
const i32 = new Int32Array([-5, 300, 2147483647, -2147483648, 17]), u32 = new Uint32Array([4294967295, 2147483648, 4]);
let acc = ""; for (let i = 0; i < 5; i++) acc += u8(i32[i]) + "," + clamp(i32[i], -2, 200) + ","; for (let i = 0; i < 4; i++) acc += u8(u32[i]) + "," + clamp(u32[i], 0, 9) + ","; console.log(acc);
let sum = 0; for (let i = -10; i < 600; i++) sum = (sum + u8(i * 1.5) * 3 + u8((i * 7 / 2) | 0) + clamp(i, 0, 99)) | 0; console.log(sum);
console.log((id(2147483647 + 2147483647) * 2097151) | 0, u8(u8(1e9) * 2) | 0, (u8(Infinity) ^ 5) + (mask(77) | 0));
// reads the facts prove a Number, Boolean, null or undefined
const holes = [300, 2.5, , -4, 99], flt = new Float64Array([260.5, -1, NaN, 7.9]);
function elems(): string { let r = ""; for (let i = 0; i < 7; i++) r += u8(holes[i]!) + "," + u8(flt[i]) + "," + u8(holes[i & 3]!) + "," + (u8(flt[i & 1]) | 0) + ";"; return r; }
class Prims { b = true; z: any = null; u: any = undefined; m: any = 3.7; n = 1e9; flip(): void { this.m = this.m === true ? null : true; } }
function prims(p: Prims): string { let r = ""; for (let i = 0; i < 3; i++) { r += [u8(p.b as any), u8(p.z), u8(p.u), u8(p.m), u8(p.n), clamp(p.b as any, 0, 9), clamp(p.u, 0, 9)].join() + ";"; p.flip(); } return r; }
function maybe(n: number): string { let v: number | undefined; let r = ""; for (let i = 0; i < n; i++) { r += u8(v!) + ","; if (i & 1) v = i * 90.5; } return r + u8(v!); }
console.log(elems(), prims(new Prims()), maybe(5), maybe(0));
