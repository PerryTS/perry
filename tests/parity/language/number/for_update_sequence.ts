// The update of a `for` runs after the test and the body, and its parts run
// left to right: a read the update makes after its own write of a local sees
// the written value, a read before the write sees the value the test saw.
// The same reads in `while` / `do-while` tests, `?:`, `&&`, `switch` and
// destructuring defaults.
// lower
function f_a1(a: number[]): string { let i = 2, j = 0, s = 0; for (; i >= 0; i--, j = i) s += i; return j + ":" + a[j] + ":" + s; }
console.log(f_a1([11, 12, 13, 14]));
// upper n
function f_b1(a: number[], n: number): string { let i = 0, j = 0, s = 0; for (; i < n; i++, j = i) s += a[i]; return j + ":" + a[j] + ":" + s; }
console.log(f_b1([11, 12, 13, 14], 4));
// upper len
function f_b2(a: number[]): string { let i = 0, j = 0, s = 0; for (; i < a.length; i++, j = i) s += a[i]; return j + ":" + a[j] + ":" + s; }
console.log(f_b2([11, 12, 13, 14]));
// read in update
function f_b3(a: number[]): string { let i = 0, s = 0; let t: any = -1; for (; i < a.length; i++, t = a[i]) s += a[i]; return i + ":" + t + ":" + s; }
console.log(f_b3([11, 12, 13, 14]));
// let len
function f_b4(a: number[]): string { let j = 0, s = 0; for (let i = 0; i < a.length; i++, j = i) s += a[i]; return j + ":" + a[j] + ":" + s; }
console.log(f_b4([11, 12, 13, 14]));
// let read in update
function f_b5(a: number[]): string { let s = 0; let t: any = -1; for (let i = 0; i < a.length; i++, t = a[i]) s += a[i]; return t + ":" + s; }
console.log(f_b5([11, 12, 13, 14]));
// let lower read in update
function f_b6(a: number[]): string { let s = 0; let t: any = -1; for (let i = a.length - 1; i >= 0; i--, t = a[i]) s += a[i]; return t + ":" + s; }
console.log(f_b6([11, 12, 13, 14]));
// store past end
function f_c1(a: number[]): string { let i = 0, j = 0; for (; i < a.length; i++, j = i) {} a[j] = 7; return a.length + ":" + a.join(","); }
console.log(f_c1([11, 12, 13, 14]));
// store minus1
function f_c2(a: number[]): string { let i = 2, j = 0; for (; i >= 0; i--, j = i) {} a[j] = 7; return a.length + ":" + (a as any)[-1] + ":" + Object.keys(a).join(",") + ":" + a.join(","); }
console.log(f_c2([11, 12, 13, 14]));
// store in update end
function f_c3(a: number[]): string { const n = a.length; for (let i = 0; i < n; i++, a[i] = 7) {} return a.length + ":" + a.join(","); }
console.log(f_c3([11, 12, 13, 14]));
// store in update minus1
function f_c4(a: number[]): string { const n = a.length; for (let i = n - 1; i >= 0; i--, a[i] = 7) {} return a.length + ":" + (a as any)[-1] + ":" + Object.keys(a).join(",") + ":" + a.join(","); }
console.log(f_c4([11, 12, 13, 14]));
// store past end n
function f_c5(a: number[], n: number): string { let i = 0, j = 0; for (; i < n; i++, j = i) a[i] = i; a[j] = 7; const b = [1, 2, 3]; return a.length + ":" + a.join(",") + ":" + b.join(","); }
console.log(f_c5([11, 12, 13, 14], 4));
// u8 read
function f_d1(u: Uint8Array): string { let i = 0, j = 0, s = 0; for (; i < u.length; i++, j = i) s += u[i]; return j + ":" + u[j] + ":" + s; }
console.log(f_d1(new Uint8Array([1, 2, 3, 4])));
// f64 store
function f_d2(u: Float64Array): string { let i = 0, j = 0; for (; i < u.length; i++, j = i) {} u[j] = 7; const v = new Float64Array([9, 9]); return u.length + ":" + u.join(",") + ":" + v.join(","); }
console.log(f_d2(new Float64Array([1, 2, 3, 4])));
// i32 store in update minus1
function f_d3(u: Int32Array): string { for (let i = u.length - 1; i >= 0; i--, u[i] = 7) {} return u.length + ":" + u.join(",") + ":" + (u as any)[-1]; }
console.log(f_d3(new Int32Array([1, 2, 3, 4])));
// buffer
function f_d4(b: Buffer): string { let i = 0, j = 0, s = 0; for (; i < b.length; i++, j = i) s += b[i]; const r = b[j]; b[j] = 7; return j + ":" + r + ":" + s + ":" + b.length + ":" + b.join(","); }
console.log(f_d4(Buffer.from([1, 2, 3, 4])));
// dataview
function f_d5(dv: DataView): string { let i = 0, j = 0, s = 0; for (; i < dv.byteLength; i++, j = i) s += dv.getUint8(i); let r: any; try { r = dv.getUint8(j); } catch (e) { r = (e as Error).name; } let w: any = "ok"; try { dv.setUint8(j, 7); } catch (e) { w = (e as Error).name; } return j + ":" + r + ":" + w + ":" + s; }
console.log(f_d5(new DataView(new ArrayBuffer(4))));
// string index
function f_d6(t: string): string { let i = 0, j = 0, s = ""; for (; i < t.length; i++, j = i) s += t[i]; return j + ":" + t[j] + ":" + t.charCodeAt(j) + ":" + t.charAt(j).length + ":" + s; }
console.log(f_d6("abcd"));
// charcode in update
function f_d7(t: string): string { let c = -1, s = 0; for (let i = 0; i < t.length; i++, c = t.charCodeAt(i)) s += t.charCodeAt(i); return c + ":" + s; }
console.log(f_d7("abcd"));
// string lower
function f_d8(t: string): string { let i = t.length - 1, j = 0, s = ""; for (; i >= 0; i--, j = i) s += t[i]; return j + ":" + t[j] + ":" + t.charCodeAt(j) + ":" + s; }
console.log(f_d8("abcd"));
// u8 let read in update
function f_d9(u: Uint8Array): string { let s = 0; let t: any = -1; for (let i = 0; i < u.length; i++, t = u[i]) s += u[i]; return t + ":" + s; }
console.log(f_d9(new Uint8Array([1, 2, 3, 4])));
// predec value
function f_e1(a: number[]): string { let i = 2, j = 0, s = 0; for (; i >= 0; j = --i) s += i; return j + ":" + a[j] + ":" + s; }
console.log(f_e1([11, 12, 13, 14]));
// postdec value
function f_e2(a: number[]): string { let i = 2, j = 0, k = 0, s = 0; for (; i >= 0; j = i--, k = i) s += i; return j + ":" + a[j] + ":" + k + ":" + a[k] + ":" + s; }
console.log(f_e2([11, 12, 13, 14]));
// compound
function f_e3(a: number[]): string { let i = 2, j = 0, s = 0; for (; i >= 0; j = (i -= 1)) s += i; return j + ":" + a[j] + ":" + s; }
console.log(f_e3([11, 12, 13, 14]));
// chain assign
function f_e4(a: number[]): string { let i = 2, j = 0, s = 0; for (; i >= 0; j = i = i - 1) s += i; return j + ":" + a[j] + ":" + s; }
console.log(f_e4([11, 12, 13, 14]));
// assign then read
function f_e5(a: number[]): string { let i = 2, j = 0, s = 0; for (; i >= 0; i = i - 1, j = i) s += i; return j + ":" + a[j] + ":" + s; }
console.log(f_e5([11, 12, 13, 14]));
// pluseq upper
function f_e6(a: number[]): string { let i = 0, j = 0, s = 0; for (; i < a.length; i += 1, j = i) s += a[i]; return j + ":" + a[j] + ":" + s; }
console.log(f_e6([11, 12, 13, 14]));
// step2
function f_e7(a: number[]): string { let i = 0, j = 0, s = 0; for (; i < a.length; i += 3, j = i) s += a[i]; return j + ":" + a[j] + ":" + s; }
console.log(f_e7([11, 12, 13, 14]));
// same expr
function f_e8(a: number[]): string { let i = 0, s = 0; let t: any = -1; for (; i < a.length; t = a[++i]) s += a[i]; let u: any = -1; for (i = 0; i < a.length; u = a[i += 1]) s += 1; let v: any = -1; for (i = 0; i < a.length; v = (i++, a[i])) s += 1; return t + ":" + u + ":" + v + ":" + s; }
console.log(f_e8([11, 12, 13, 14]));
// cond write
function f_f1(a: number[]): string { let i = 2, j = 0, s = 0; for (; i >= 0; (i > -5 ? i-- : 0), j = i) s += i; return j + ":" + a[j] + ":" + s; }
console.log(f_f1([11, 12, 13, 14]));
// and write
function f_f2(a: number[]): string { let i = 2, j = 0, s = 0; for (; i >= 0; i >= 0 && i--, j = i) s += i; return j + ":" + a[j] + ":" + s; }
console.log(f_f2([11, 12, 13, 14]));
// closure write
function f_f3(a: number[]): string { let i = 2, j = 0, s = 0; const dec = () => { i--; }; for (; i >= 0; dec(), j = i) s += i; return j + ":" + a[j] + ":" + s; }
console.log(f_f3([11, 12, 13, 14]));
// cond two writes
function f_f4(a: number[]): string { let i = 3, j = 0, s = 0; for (; i >= 0; (s > 4 ? (i -= 2) : i--), j = i) s += i; return j + ":" + a[j] + ":" + s; }
console.log(f_f4([11, 12, 13, 14]));
// arms order
function f_f5(a: number[]): string { let i = 3, j = 0, s = 0; for (; i >= 0; (s & 1) ? (i--, j = i) : (j = i, i--)) s += i; return i + ":" + j + ":" + a[j] + ":" + s; }
function g_f5(a: number[]): string { let i = 0, j = 0, s = 0; for (; i >= 0; (s & 1) ? (j = i, i--) : (i--, j = i)) s += i; return i + ":" + j + ":" + a[j] + ":" + s; }
console.log(f_f5([11, 12, 13, 14]), g_f5([11, 12, 13, 14]));
// or write
function f_f6(a: number[]): string { let i = 2, j = 0, s = 0; for (; i >= 0; i < -9 || i--, j = i) s += i; return j + ":" + a[j] + ":" + s; }
console.log(f_f6([11, 12, 13, 14]));
// closure in loop write
function f_f8(a: number[]): string { let j = 0, s = 0; const fs: Array<() => number> = []; for (let i = 2; i >= 0; i--, j = i) { fs.push(() => i); s += i; } return j + ":" + a[j] + ":" + s + ":" + fs.map(x => x()).join(","); }
console.log(f_f8([11, 12, 13, 14]));
// continue
function f_g1(a: number[]): string { let i = 2, j = 0, s = 0; for (; i >= 0; i--, j = i) { if (i === 1) continue; s += a[i]; } return j + ":" + a[j] + ":" + s; }
console.log(f_g1([11, 12, 13, 14]));
// continue body write
function f_g2(a: number[], n: number): string { let i = 0, j = 0, s = 0; for (; i < n; i++, j = i) { if (a[i] === 13) { i++; continue; } s += a[i]; } return j + ":" + a[j] + ":" + s; }
console.log(f_g2([11, 12, 13, 14], 4));
// labeled continue
function f_g3(a: number[]): string { let i = 0, j = 0, s = 0; outer: for (; i < a.length; i++, j = i) { for (let k = 0; k < 2; k++) { if (k === 1) continue outer; s += a[i]; } } return j + ":" + a[j] + ":" + s; }
console.log(f_g3([11, 12, 13, 14]));
// nested inner
function f_h1(a: number[]): string { let i = 0, j = 0, s = 0, t = ""; for (let r = 0; r < 2; r++) { for (i = 2; i >= 0; i--, j = i) s += i; t += j + "/" + a[j] + ";"; } return t + s; }
console.log(f_h1([11, 12, 13, 14]));
// inner update writes outer
function f_h2(a: number[]): string { let j = 0, s = 0; for (let o = 0; o < a.length; ) { for (let k = 0; k < 2; k++, o++, j = o) s += 1; } return j + ":" + a[j] + ":" + s; }
console.log(f_h2([11, 12, 13, 14]));
// outer update
function f_h3(a: number[]): string { let j = 0, s = 0; for (let o = 0; o < a.length; o++, j = o) { for (let k = 0; k < 2; k++) s += a[o]; } return j + ":" + a[j] + ":" + s; }
console.log(f_h3([11, 12, 13, 14]));
// both
function f_h4(a: number[][]): string { let p = 0, q = 0, s = 0; let t: any = -1, u: any = -1; for (let r = 0; r < a.length; r++, p = r, t = a[r]) { for (let c = 0; c < a[r].length; c++, q = c, u = a[r][c]) s += a[r][c]; } return p + ":" + q + ":" + String(t) + ":" + u + ":" + String(a[p]) + ":" + a[0][q] + ":" + s; }
console.log(f_h4([[1, 2], [3, 4]]));
// two counters
function f_i1(a: number[], n: number): string { let i = 0, j = 1, k = 0, s = 0; for (; i < n && j >= 0; i++, j--, k = j) s += a[i] + a[j]; return i + ":" + k + ":" + a[k] + ":" + s; }
console.log(f_i1([11, 12, 13, 14], 4));
// two counters upper
function f_i2(a: number[]): string { let i = 0, j = 3, k = 0, m = 0, s = 0; for (; j >= 0 && i < a.length; j--, i++, k = i, m = j) s += a[i] + a[j]; return k + ":" + a[k] + ":" + m + ":" + a[m] + ":" + s; }
console.log(f_i2([11, 12, 13, 14]));
// list null
type N_j1 = { v: number; next: N_j1 | null };
function f_j1(h: N_j1 | null): string { let p = h; let q: any = h; let s = 0; for (; p !== null; p = p.next, q = p) s += p.v; let r: any; try { r = q.v; } catch (e) { r = (e as Error).name; } return String(q) + ":" + r + ":" + s; }
console.log(f_j1({ v: 1, next: { v: 2, next: { v: 3, next: null } } }));
// truthy
type N_j3 = { v: number; next?: N_j3 };
function f_j3(h: N_j3 | undefined): string { let o = h; let q: any = h; let s = 0; for (; o; o = o.next, q = o) s += o.v; let r: any; try { r = q.v; } catch (e) { r = (e as Error).name; } return String(q) + ":" + r + ":" + s; }
console.log(f_j3({ v: 1, next: { v: 2, next: { v: 3 } } }));
// map undefined
function f_j4(m: Map<number, { v: number }>): string { let k = 0; let p = m.get(k); let q: any = p; let s = 0; for (; p !== undefined; p = m.get(++k), q = p) s += p.v; let r: any; try { r = q.v; } catch (e) { r = (e as Error).name; } return String(q) + ":" + r + ":" + s; }
console.log(f_j4(new Map([[0, { v: 5 }], [1, { v: 6 }]])));
// instanceof
class A_j5 { n: any; constructor(n: any) { this.n = n; } tag(): string { return "A_j5"; } }
class B_j5 { tag(): string { return "B_j5"; } }
function f_j5(x0: any): string { let x: any = x0, y: any = x0, n = 0; for (; x instanceof A_j5; x = x.n, y = x) n++; return y.tag() + ":" + (y instanceof A_j5) + ":" + n; }
console.log(f_j5(new A_j5(new A_j5(new B_j5()))));
// rest elem
function f_j6(...r: any[]): string { let y: any = 0, n = 0; for (; typeof r[0] === "string"; r[0] = r[0].length > 2 ? 5 : r[0] + "x", y = r[0]) n++; return typeof y + ":" + (typeof y === "string" ? y.length : y + 1) + ":" + n; }
console.log(f_j6("a", 1));
// member present
function f_j7(o0: any): string { let o: any = o0, q: any = o0, s = 0; for (; o.k !== undefined; o = o.n, q = o) s += o.k; return String(q.k) + ":" + q.z + ":" + s; }
console.log(f_j7({ k: 1, n: { k: 2, n: { z: 0 } } }));
// null in update read
type N_j8 = { v: number; next: N_j8 | null };
function f_j8(h: N_j8 | null): string { let p = h; let s = 0; let r: any = "none"; try { for (; p !== null; p = p.next, r = p.v) s += p.v; } catch (e) { r = (e as Error).name; } return r + ":" + s; }
console.log(f_j8({ v: 1, next: { v: 2, next: null } }));
// typeof number range
function f_j9(x0: any): string { let x: any = x0, y: any = 0, n = 0; for (; typeof x === "number" && x < 3; x = x === 2 ? "s" : x + 1, y = x) n++; return typeof y + ":" + y + ":" + n; }
console.log(f_j9(0));
// read before write
function f_k1(a: number[]): string { let i = 2, j = 0, s = 0; for (; i >= 0; j = i, i--) s += a[i]; return j + ":" + a[j] + ":" + s; }
console.log(f_k1([11, 12, 13, 14]));
// elem before write
function f_k2(a: number[]): string { let s = 0, t = -1; for (let i = 0; i < a.length; t = a[i], i++) s += a[i]; return t + ":" + s; }
console.log(f_k2([11, 12, 13, 14]));
// plain
function f_k3(a: number[]): string { let s = 0; for (let i = 0; i < a.length; i++) s += a[i]; for (let i = a.length - 1; i >= 0; i--) s += a[i]; return "" + s; }
console.log(f_k3([11, 12, 13, 14]));
// other local in update
function f_k4(a: number[]): string { let s = 0, t = -1, k = 0; for (let i = 0; i < a.length; k++, t = a[i], i++) s += a[i]; return t + ":" + k + ":" + s; }
console.log(f_k4([11, 12, 13, 14]));
// while
function f_l1(a: number[]): string { let i = 2, j = 0, s = 0; while (i >= 0) { s += i; i--; j = i; } return j + ":" + a[j] + ":" + s; }
console.log(f_l1([11, 12, 13, 14]));
// dowhile
function f_l2(a: number[]): string { let i = 2, j = 0, s = 0; do { s += i; i--; j = i; } while (i >= 0); return j + ":" + a[j] + ":" + s; }
console.log(f_l2([11, 12, 13, 14]));
// while step in test
function f_l3(a: number[]): string { let i = 2, j = 0, s = 0; while (i-- >= 0) { j = i; s += 1; } return i + ":" + a[i] + ":" + j + ":" + a[j] + ":" + s; }
console.log(f_l3([11, 12, 13, 14]));
// while postdec read
function f_l4(a: number[]): string { let i = a.length, s = 0; while (i-- > 0) s += a[i]; return i + ":" + a[i] + ":" + s; }
console.log(f_l4([11, 12, 13, 14]));
// dowhile predec
function f_l5(a: number[]): string { let i = 2, j = 0; do { j = i; } while (--i >= 0); return i + ":" + a[i] + ":" + j + ":" + a[j]; }
console.log(f_l5([11, 12, 13, 14]));
// for step in test
function f_l6(a: number[]): string { let i = a.length, j = 9, s = 0; for (; i-- > 0; j = i) s += a[i]; return i + ":" + a[i] + ":" + j + ":" + a[j] + ":" + s; }
console.log(f_l6([11, 12, 13, 14]));
// while assign in test
function f_l7(a: number[]): string { let i = 3, s = 0; let t: any = -1; while ((i -= 1) >= 0) { s += a[i]; } t = a[i]; return i + ":" + t + ":" + s; }
console.log(f_l7([11, 12, 13, 14]));
// if step in test
function f_l8(a: number[], i: number): string { if (i++ < a.length) return i + ":" + a[i]; return "no"; }
function g_l8(a: number[], i: number): string { if (i-- >= 0) return i + ":" + a[i]; return "no"; }
function h_l8(a: number[], i: number): string { if (++i <= a.length) return i + ":" + a[i]; return "no"; }
console.log(f_l8([11, 12, 13, 14], 3), g_l8([11, 12, 13, 14], 0), h_l8([11, 12, 13, 14], 3));
// and chain write
function f_l9(a: number[], i: number): string { return (i < a.length && (i++, true) && a[i] === undefined) ? "u" + i : "d" + i; }
function g_l9(a: number[], i: number): string { return (i >= 0 && i-- >= 0 && a[i] === undefined) ? "u" + i : "d" + i; }
function h_l9(a: number[], i: number): string { let r: any = 0; if (i < a.length && (r = a[++i]) === undefined) return "u" + i + r; return "d" + i + r; }
console.log(f_l9([11, 12, 13, 14], 3), g_l9([11, 12, 13, 14], 0), h_l9([11, 12, 13, 14], 3));
// cond write
function f_l10(a: number[], i: number): string { const r = i >= 0 ? (i--, a[i]) : 0; return i + ":" + r; }
function g_l10(a: number[], i: number): string { const r = i < a.length ? a[i += 1] : 0; return i + ":" + r; }
function h_l10(a: number[], i: number): string { const r = i < a.length ? (i < a.length ? (i++, a[i]) : 1) : 0; return i + ":" + r; }
console.log(f_l10([11, 12, 13, 14], 0), g_l10([11, 12, 13, 14], 3), h_l10([11, 12, 13, 14], 3));
// switch
function f_l11(a: number[], i: number): string { let r: any = "d"; switch (i) { case 3: i++; r = String(a[i]); break; case 0: i--; r = String(a[i]); break; } return i + ":" + r; }
function g_l11(a: number[], i: number): string { let r: any = "d"; switch (true) { case i < a.length: i++; r = String(a[i]); break; } return i + ":" + r; }
function h_l11(a: number[], i: number): string { let r: any = "d"; switch (i) { case 2: i += 2; case 3: r = String(a[i]); } return i + ":" + r; }
console.log(f_l11([11, 12, 13, 14], 3), f_l11([11, 12, 13, 14], 0), g_l11([11, 12, 13, 14], 3), h_l11([11, 12, 13, 14], 2), h_l11([11, 12, 13, 14], 3));
// destructuring default
function f_l12(a: number[], i: number): string { if (i < a.length) { const [p = (i++, 0), q = a[i]] = [] as any[]; return i + ":" + p + ":" + q; } return "no"; }
function g_l12(a: number[], i: number): string { if (i >= 0) { const { p = i--, q = a[i] } = {} as any; return i + ":" + p + ":" + q; } return "no"; }
function h_l12(a: number[], i: number, x = (i++, 1), y: any = i < a.length ? "in" : a[i]): string { return i + ":" + x + ":" + y; }
console.log(f_l12([11, 12, 13, 14], 3), g_l12([11, 12, 13, 14], 0), h_l12([11, 12, 13, 14], 3));
// dowhile test write
function f_l13(a: number[]): string { let i = 2, j = 0, n = 0; do { n++; } while (i >= 0 && (i--, j = i, true)); return i + ":" + j + ":" + a[j] + ":" + n; }
function g_l13(a: number[]): string { let i = 0, j = 0, n = 0; do { n++; } while (i < a.length && (j = ++i) > 0); return i + ":" + j + ":" + a[j] + ":" + n; }
console.log(f_l13([11, 12, 13, 14]), g_l13([11, 12, 13, 14]));
// while test and write
function f_l14(a: number[]): string { let i = 2, j = 0, n = 0; while (i >= 0 && (i--, j = i, true)) n++; return i + ":" + j + ":" + a[j] + ":" + n; }
function g_l14(a: number[]): string { let i = 0, n = 0; let t: any = -1; while (i < a.length && (t = a[++i], true)) n++; return i + ":" + t + ":" + n; }
function h_l14(a: number[]): string { let i = 0, n = 0; let t: any = -1; for (; i < a.length && (t = a[++i], true); ) n++; return i + ":" + t + ":" + n; }
console.log(f_l14([11, 12, 13, 14]), g_l14([11, 12, 13, 14]), h_l14([11, 12, 13, 14]));
// after loop
function f_l15(a: number[]): string { let i = 0; for (; i < a.length; i++) {} const r = a[i]; let k = a.length - 1; for (; k >= 0; k--) {} return i + ":" + r + ":" + k + ":" + a[k]; }
console.log(f_l15([11, 12, 13, 14]));
// callback
function f_m1(a: number[]): string { let r = ""; [0].forEach(() => { let i = 2, j = 0, s = 0; for (; i >= 0; i--, j = i) s += i; r = j + ":" + a[j] + ":" + s; }); return r; }
console.log(f_m1([11, 12, 13, 14]));
// generator
function* g_m2(a: number[]): Generator<any> { let i = 2, j = 0; for (; i >= 0; i--, j = i) yield i; yield j; yield a[j]; let k = 0, m = 0; for (; k < a.length; k++, m = k) yield a[k]; yield m; yield a[m]; }
console.log([...g_m2([11, 12, 13, 14])].map(String).join(","));
// async
async function f_m3(a: number[]): Promise<string> { let i = 2, j = 0, s = 0; for (; i >= 0; i--, j = i) s += await Promise.resolve(i); let t: any = -1; for (let k = 0; k < a.length; k++, t = a[k]) await null; return j + ":" + a[j] + ":" + s + ":" + t; }
f_m3([11, 12, 13, 14]).then(r => console.log(r));
// callback upper store
function f_m4(a: number[]): string { const b = [1, 2, 3, 4]; a.slice(0, 1).map(() => { let j = 0; for (let i = 0; i < b.length; i++, j = i) {} b[j] = 7; }); return b.length + ":" + b.join(","); }
console.log(f_m4([11, 12, 13, 14]));
// method
class C_m5 { a: number[] = [11, 12, 13, 14]; run(): string { let i = 0, j = 0, s = 0; for (; i < this.a.length; i++, j = i) s += this.a[i]; let t: any = -1; for (let k = 0; k < this.a.length; k++, t = this.a[k]) {} return j + ":" + this.a[j] + ":" + s + ":" + t; } }
console.log(new C_m5().run());
// destructure array
function f_n1(a: number[]): string { let i = 2, j = 0, s = 0; for (; i >= 0; [i] = [i - 1], j = i) s += i; return j + ":" + a[j] + ":" + s; }
console.log(f_n1([11, 12, 13, 14]));
// destructure object
function f_n2(a: number[]): string { let i = 0, j = 0, s = 0; let t: any = -1; for (; i < a.length; ({ i } = { i: i + 1 }), j = i, t = a[i]) s += a[i]; return j + ":" + a[j] + ":" + t + ":" + s; }
console.log(f_n2([11, 12, 13, 14]));
// swap
function f_n3(a: number[]): string { let i = 2, k = -1, j = 0, s = 0; for (; i >= 0; [i, k] = [k, i], j = i) s += i; return j + ":" + a[j] + ":" + k + ":" + s; }
console.log(f_n3([11, 12, 13, 14]));
// captured upper
function f_n4(a: number[]): string { let i = 0, j = 0, s = 0; let t: any = -1; const inc = () => { i++; }; for (; i < a.length; inc(), j = i, t = a[i]) s += a[i]; return j + ":" + a[j] + ":" + t + ":" + s; }
console.log(f_n4([11, 12, 13, 14]));
// cond one arm
function f_n6(a: number[], c: boolean): string { let i = 2, j = 0, s = 0; for (; i >= 0; c ? i-- : 0, j = i) { s += i; if (!c) i--; } return j + ":" + a[j] + ":" + s; }
function g_n6(a: number[], c: boolean): string { let s = 0; let t: any = -1; for (let i = 0; i < a.length; c && i++, t = a[i]) { s += a[i]; if (!c) i++; } return t + ":" + s; }
console.log(f_n6([11, 12, 13, 14], true), f_n6([11, 12, 13, 14], false), g_n6([11, 12, 13, 14], true), g_n6([11, 12, 13, 14], false));
// nullish assign
function f_n7(a: number[]): string { let s = 0; let t: any = -1; let z: any = null; for (let i = 0; i < a.length; z ??= (i++, 1), z = null, t = a[i]) s += a[i]; return t + ":" + s; }
console.log(f_n7([11, 12, 13, 14]));
// store after captured
function f_n8(a: number[]): string { const n = a.length; let i = 0; const inc = () => { i++; }; for (; i < n; inc(), a[i] = 7) {} return a.length + ":" + a.join(","); }
console.log(f_n8([11, 12, 13, 14]));
// diff read
function f_o1(a: number[]): string { const n = a.length; let i = 0, s = 0; let t: any = -1; for (; n - i > 0; i++, t = a[i]) s += a[i]; return i + ":" + t + ":" + s; }
console.log(f_o1([11, 12, 13, 14]));
// diff store
function f_o2(a: number[]): string { const n = a.length; let i = 0; for (; n - i >= 1; i++, a[i] = 7) {} return a.length + ":" + a.join(","); }
console.log(f_o2([11, 12, 13, 14]));
// diff len
function f_o3(a: number[]): string { let j = 0, s = 0; let t: any = -1; for (let i = 0; a.length - i > 0; i++, j = i, t = a[i]) s += a[i]; return j + ":" + a[j] + ":" + t + ":" + s; }
console.log(f_o3([11, 12, 13, 14]));
// null arm write
type N_p1 = { v: number; next: N_p1 | null };
function f_p1(h: N_p1 | null): string { let p = h; let q: any = h; let s = 0; for (; p !== null; (s > -1 ? (p = p.next) : 0), q = p) s += p.v; let r: any; try { r = q.v; } catch (e) { r = (e as Error).name; } return String(q) + ":" + r + ":" + s; }
console.log(f_p1({ v: 1, next: { v: 2, next: { v: 3, next: null } } }));
// typeof and write
function f_p2(x0: any): string { let x: any = x0, y: any = "", n = 0; for (; typeof x === "string"; n > -1 && (x = x.length < 4 ? x + "c" : x.length), y = x) n++; return typeof y + ":" + (typeof y === "string" ? y.length : y + 1) + ":" + n; }
console.log(f_p2("ab"));
// null inner sequence
type N_p3 = { v: number; next: N_p3 | null };
function f_p3(h: N_p3 | null): string { let p = h; let q: any = h; let s = 0; let r: any = "none"; try { for (; p !== null; q = (p = p.next, 0), r = p.v) s += p.v; } catch (e) { r = (e as Error).name; } return r + ":" + q + ":" + s; }
console.log(f_p3({ v: 1, next: { v: 2, next: null } }));
// null destructure
type N_p4 = { v: number; next: N_p4 | null };
function f_p4(h: N_p4 | null): string { let p = h; let q: any = h; let s = 0; for (; p !== null; ({ next: p } = p), q = p) s += p.v; let r: any; try { r = q.v; } catch (e) { r = (e as Error).name; } return String(q) + ":" + r + ":" + s; }
console.log(f_p4({ v: 1, next: { v: 2, next: { v: 3, next: null } } }));
// undefined logical assign
function f_p5(a: Array<number[] | undefined>): string { let k = 0, s = 0; let p = a[0]; let r: any = "none"; try { for (; p !== undefined; p &&= a[++k], s += p.length) s += 100; } catch (e) { r = (e as Error).name; } return r + ":" + s; }
console.log(f_p5([[1], [1, 2], undefined]));
// range arg write
function id_p6(x: number): number { return x; }
function f_p6(a: number[]): string { let s = 0; let t: any = -1; for (let i = 0; i < a.length; s += id_p6(i += 1) * 0, t = a[i]) s += a[i]; let u: any = -1; for (let i = a.length - 1; i >= 0; s += [i -= 1].length * 0, u = a[i]) s += 1; return t + ":" + u + ":" + s; }
console.log(f_p6([11, 12, 13, 14]));
