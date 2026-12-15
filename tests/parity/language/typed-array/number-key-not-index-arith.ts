// Typed-array reads with Number keys that are no valid index, and exotic operands of - * /.
Object.defineProperty(Uint8Array.prototype, "y", { get() { return "yy"; }, configurable: true });
const u = new Uint8Array([10, 20, 30, 40]);
function rd(a: Uint8Array, k: number): any { return a[k]; }
const ks = [0, 3, 4, -1, 1.5, NaN, Infinity, -Infinity, 2 ** 32, 2 ** 32 - 1, -0, 1e21];
console.log(ks.map((k) => String(rd(u, k))).join(","));
function rds(a: Uint8Array, k: any): any { return a[k]; }
console.log([ "x", "y", "-1", "1.5", "-0", "2", "02" ].map((k) => String(rds(u, k))).join(","));
function sub(a: Uint8Array, b: Uint8Array, n: number): number[] { const r: number[] = []; for (let i = -1; i <= n; i++) r.push(a[i] - b[i]); return r; }
console.log(sub(u, new Uint8Array([1, 2, 3, 4]), 4).join(","));
function mul(a: Uint8Array, b: Uint8Array, i: number): any { return a[i] * b[i]; }
function div(a: Uint8Array, b: Uint8Array, i: number): any { return a[i] / b[i]; }
const lie: any = ["6", { valueOf() { return 3; } }, null, undefined];
console.log([0, 1, 2, 3, 4].map((i) => [sub(lie, u, 0)[1], mul(lie, u, i), div(u, lie, i)].join("|")).join(" "));
const big: any = new BigInt64Array([5n, 6n]);
try { console.log(mul(big, u, 0)); } catch (e) { console.log("TypeError", e instanceof TypeError); }
const bb: any = new BigInt64Array([2n]);
console.log(String(mul(big, bb, 0)), String(div(big, bb, 0)), String(sub(big, bb, 0)[1]));
const f32: any = new Float32Array([1.5, 2.25]);
console.log(sub(f32, u, 1).join(","), mul(f32, u, 1), div(f32, u, 0));
// A byte-read key that misses is undefined: the property "undefined", not an index.
const tbl = new Uint8Array(4);
(tbl as any).undefined = "hole";
function viaMiss(bytes: Uint8Array, n: number): string { let o = ""; for (let i = 0; i < n; i++) o += String(tbl[bytes[i]]) + ","; return o; }
console.log(viaMiss(new Uint8Array([1, 2]), 4));
function viaMissArith(bytes: Uint8Array, n: number): string { let o = ""; for (let i = 0; i < n; i++) o += String(tbl[bytes[i]] - 1) + ","; return o; }
console.log(viaMissArith(new Uint8Array([3]), 2));
