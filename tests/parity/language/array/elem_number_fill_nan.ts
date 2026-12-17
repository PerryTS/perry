// NaN bit patterns that look like tagged words, read as numbers and stored
// by loops into arrays that also hold objects.
class Rec { v: number; constructor(v: number) { this.v = v; } }
const pats = [0x7ffd000000001000n, 0x7fff000000002008n, 0x7ffa000000003010n, 0x7ffc000000000001n, 0x7ffc000000000010n, 0x7ffe000000000005n, 0x7ff9000000000041n, 0xfffd000000001000n, 0xfff9000000000008n, 0x7ff0000000000001n, 0x7ff8000000000000n, 0xfff8000000000000n, 0x3ff8000000000000n, 0x0000000000001008n];
const n = pats.length;
const buf = new ArrayBuffer(8 * n), big = new BigUint64Array(buf), f64 = new Float64Array(buf), dv = new DataView(buf);
for (let i = 0; i < n; i++) big[i] = pats[i];
const be = new DataView(new ArrayBuffer(8 * n));
for (let i = 0; i < n; i++) be.setBigUint64(i * 8, pats[i]);
const u32 = new Uint32Array([0x7fc00001, 0xffc12345, 0x7f800001, 0x7fffffff, 0x3fc00000]), f32 = new Float32Array(u32.buffer);
let junk: any = null;
function churn(m: number): void { for (let i = 0; i < m; i++) junk = { i, p: i % 50 ? junk : null, t: [i] }; }
function text(a: any[]): string { let s = ""; for (let i = 0; i < a.length; i++) s += (a[i] instanceof Rec ? "R" + a[i].v : typeof a[i] + ":" + a[i]) + " "; return s; }
function fromF64(): any[] { const a = new Array(n); for (let j = 0; j < n; j++) a[j] = f64[j]; a[0] = new Rec(1); for (let j = 1; j < n; j++) a[j] = f64[j]; return a; }
function fromView(): any[] { const a = new Array(n); for (let j = 0; j < n; j++) a[j] = be.getFloat64(j * 8); a[1] = new Rec(2); for (let j = 2; j < n; j++) a[j] = -dv.getFloat64(j * 8, true); return a; }
function math(): any[] { const a = new Array(n); for (let j = 0; j < n; j++) a[j] = -f64[j]; a[0] = new Rec(3); for (let j = 1; j < n; j++) a[j] = Math.abs(f64[j]) + 1; return a; }
function single(): any[] { const a = new Array(5); for (let j = 0; j < 5; j++) a[j] = f32[j]; a[4] = new Rec(4); for (let j = 0; j < 4; j++) a[j] = f32[j] * 2; return a; }
const held: any[] = [];
for (let r = 0; r < 200; r++) { held.push(fromF64(), fromView(), math(), single()); churn(1000); }
for (const k of [0, 1, 2, 3, 796, 797, 798, 799]) console.log(text(held[k]));
let nan = 0; for (const a of held) for (let j = 0; j < a.length; j++) if (a[j] !== a[j]) nan++;
console.log(nan);
