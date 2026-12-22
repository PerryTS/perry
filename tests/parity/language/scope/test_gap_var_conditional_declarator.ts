// A `var` has one binding per function. A read outside the statement list of
// a declarator sees `undefined` when the declarator did not run, and another
// declarator's value when that one ran.
class A { x = 1; n(): string { return "A"; } }
class B { y = 2; n(): string { return "B"; } }
const T: [string, () => unknown][] = [];
const add = (n: string, f: (c: any) => unknown) => { for (const c of [false, true]) T.push([n + " " + c, () => f(c)]); };
function a1(c: boolean): any { if (c) { var x: any = "s"; } else { var x: any = 3; } return x + 1; }
function a2(c: boolean): any { if (c) { var x: any = "s"; } else { var x: any = 3; } return x * 2; }
function a3(c: boolean): any { if (c) { var x: any = "s"; } else { var x: any = 3; } return typeof x; }
function a4(c: boolean): any { if (c) { var x: any = [1, 2]; } else { var x: any = "abc"; } return x.length; }
function a5(c: boolean): any { if (c) { var x: any = [1, 2]; } else { var x: any = "abc"; } return x[1]; }
function a6(c: boolean): any { if (c) { var x: any = "s"; } else { var x: any = undefined; } return x === undefined; }
function a7(c: boolean): any { if (c) { var x: any = 5n; } else { var x: any = 5; } return x === 5; }
function a8(c: boolean): any { if (c) { var x: any = 5n; } else { var x: any = 5; } return String(x + x); }
function a9(c: boolean): any { if (c) { var x: any = null; } else { var x: any = 5; } return x === null; }
function b1(c: boolean): any { if (c) { var o: any = new A(); } else { var o: any = new B(); } return o.n(); }
function b2(c: boolean): any { if (c) { var o: any = new A(); } else { var o: any = new B(); } return [o.x, o.y].join(); }
function b3(c: boolean): any { if (c) { var K: any = A; } else { var K: any = B; } return new K().n(); }
function b4(c: boolean): any { if (c) { var f: any = () => 1; } else { var f: any = (q: any) => "q" + q; } return f(7); }
function b5(c: boolean): any { if (c) { var f: any = () => 1; } return f === undefined; }
function b6(c: boolean): any { if (c) { var f: any = () => 1; } return f(); }
function b7(c: boolean): any { if (c) { var K: any = A; } return new K().n(); }
function b8(c: boolean): any { if (c) { var o = new A(); } return o === undefined; }
function b9(c: boolean): any { if (c) { var o = new A(); } return o!.x; }
function c1(c: boolean): any { if (c) { var o = new A(); } return o!.n(); }
function c2(c: boolean): any { if (c) { var s = "abc"; } return s === undefined; }
function c3(c: boolean): any { if (c) { var s = "abc"; } return s!.length; }
function c4(c: boolean): any { if (c) { var s = "abc"; } return s!.charCodeAt(1); }
function c5(c: boolean): any { if (c) { var s = "abc"; } return s + "x"; }
function c6(c: boolean): any { if (c) { var s = "abc"; } return s ? 1 : 2; }
function c7(c: boolean): any { if (c) { var s = "abc"; } return s == null; }
function c8(c: boolean): any { if (c) { var s = "abc"; } return s! < "b"; }
function c9(c: boolean): any { if (c) { var a = [1, 2, 3]; } return a!.length; }
function d1(c: boolean): any { if (c) { var a = [1, 2, 3]; } return a === undefined; }
function d2(c: boolean): any { if (c) { var a = [1, 2, 3]; } return a![1]; }
function d4(c: boolean): any { if (c) { var a = [1, 2, 3]; } return a!.push(4); }
function d5(c: boolean): any { if (c) { var a = new Uint32Array(3); } return a!.length; }
function d6(c: boolean): any { if (c) { var a = new Uint32Array(3); } return a![1]; }
function d7(c: boolean): any { if (c) { var a = new Uint32Array(3); } return a === undefined; }
function d8(c: boolean): any { if (c) { var a = new Float64Array(3); } let s = 0; for (let i = 0; i < 3; i++) s += a![i]; return s; }
function d9(c: boolean): any { if (c) { var b = true; } return b === undefined; }
function e1(c: boolean): any { if (c) { var b = true; } return b === true; }
function e2(c: boolean): any { if (c) { var b = false; } return b === false; }
function e3(c: boolean): any { if (c) { var b = false; } return b! ? 1 : 2; }
function e4(c: boolean): any { if (c) { var b = 5n; } return b === undefined; }
function e5(c: boolean): any { if (c) { var b = 5n; } return String(b! + 1n); }
function e6(c: boolean): any { if (c) { var b = 5n; } return b! > 1n; }
function e7(c: boolean): any { if (c) { var b = 5n; } return b! === 5n; }
function e8(c: boolean): any { if (c) { var m = new Map([[1, 2]]); } return m!.get(1); }
function e9(c: boolean): any { if (c) { var m = new Map([[1, 2]]); } return m === undefined; }
function f1(c: boolean): any { if (c) { var m = new Set([1]); } return m!.size; }
function f2(c: boolean): any { if (c) { var o = { p: 4 }; } return o === undefined; }
function f3(c: boolean): any { if (c) { var o = { p: 4 }; } return o!.p; }
function f4(c: boolean): any { if (c) { var o = { p: 4 }; } return o?.p; }
function f5(c: boolean): any { if (c) { var w = 3; } return w! + 1; }
function f6(c: boolean): any { if (c) { var w = 3; } return w! | 0; }
function f7(c: boolean): any { if (c) { var w = 3; } return String(w); }
function f8(c: boolean): any { if (c) { var w = 3; } return `${w}`; }
function f9(c: boolean): any { if (c) { var w = 3; } return JSON.stringify([w]); }
function g1(c: boolean): any { if (c) { var w = 3; } return w!.toString(); }
function g2(c: boolean): any { if (c) { var w = 3; } return w!.toFixed(1); }
function g3(c: boolean): any { if (c) { var w = 3; } return w! > 1; }
function g4(c: boolean): any { if (c) { var w = 3; } return w! < 1 || w! >= 1; }
function g5(c: boolean): any { if (c) { var w = 3; } return w ? 1 : 2; }
function g6(c: boolean): any { if (c) { var w = 3; } else { return w === undefined; } return w; }
function g7(c: boolean): any { switch (c) { case true: var w = 3; break; default: break; } return w === undefined; }
function g8(c: boolean): any { switch (c) { case true: var w = 3; case false: return w === undefined; } }
function g9(c: boolean): any { try { if (!c) throw 1; var w = 3; } catch { return w === undefined; } return w; }
function h1(c: boolean): any { try { if (!c) throw 1; var w = 3; } catch { } return w === undefined; }
function h2(c: boolean): any { L: { if (!c) break L; var w = 3; } return w === undefined; }
function h3(c: boolean): any { let r = ""; for (let i = 0; i < 3; i++) { r += w === undefined; var w = 3; } return r; }
function h4(c: boolean): any { let r = ""; for (let i = 0; i < 3; i++) { r += w === undefined; if (i === 1) { var w = 3; } } return r; }
function h5(c: boolean): any { let i = 0; do { i++; if (!c) continue; var w = 3; } while (i < 2 && w === undefined); return i + ":" + w; }
function h6(c: boolean): any { const g = () => w === undefined; if (c) { var w = 3; } return g(); }
function h7(c: boolean): any { if (c) { var w = 3; } const g = () => w === undefined; return g(); }
function h8(c: boolean): any { while (c) { var w = 3; break; } return w === undefined; }
function h9(c: boolean): any { for (; c;) { var w = 3; c = false; } return w === undefined; }
function i1(c: boolean): any { for (const x of c ? [1] : []) { var w = x; } return w === undefined; }
function i2(c: boolean): any { for (var k in (c ? { q: 1 } : {})) { } return k! === undefined; }
function i3(c: boolean): any { for (var x of c ? [1] : []) { } return x! === undefined; }
function i5(c: boolean): any { if (c) { var [p] = [3]; } return p! === undefined; }
function i6(c: boolean): any { if (c) { var w = Math.sqrt(9); } return w! === undefined; }
function i7(c: boolean): any { if (c) { var w = 3; w++; } return w! === undefined; }
function i8(c: boolean): any { if (c) { var w = 3; w = 4; } return w! === undefined; }
function i9(c: boolean): any { let w; if (c) { w = 3; } return w === undefined; }
async function j1(c: boolean) { if (c) { var w = 3; } await 0; return w === undefined; }
function* j2(c: boolean) { if (c) { var w = 3; } yield w === undefined; }
function j3(c: any): any { return ((w?: number) => { if (c) { var w: number | undefined = 3; } return w === undefined; })(); }
function j4(c: any): any { if (c) { var c: any = 3; } return c === false; }
function j5(c: boolean): any { if (c) { var x: any = "s"; } else { var x: any = 3; } return x === "s"; }
function j6(c: boolean): any { if (c) { var x: any = 1.5; } else { var x: any = true; } return x + 1; }
class M { m(c: boolean): any { if (c) { var w = 3; } return w === undefined; } static s(c: boolean): any { if (c) { var w = 3; } return w === undefined; } get(c: boolean) { return [0].map(() => { if (c) { var w = 3; } return w === undefined; })[0]; } }
if (T.length > 5) { var top = 3; } T.push(["top", () => top === undefined]);
const M0 = new M();
for (const [k, f] of Object.entries({ a1, a2, a3, a4, a5, a6, a7, a8, a9, b1, b2, b3, b4, b5, b6, b7, b8, b9, c1, c2, c3, c4, c5, c6, c7, c8, c9, d1, d2, d4, d5, d6, d7, d8, d9, e1, e2, e3, e4, e5, e6, e7, e8, e9, f1, f2, f3, f4, f5, f6, f7, f8, f9, g1, g2, g3, g4, g5, g6, g7, g8, g9, h1, h2, h3, h4, h5, h6, h7, h8, h9, i1, i2, i3, i5, i6, i7, i8, i9, j3, j4, j5, j6 })) add(k, f as any);
add("m", (c) => M0.m(c)); add("s", (c) => M.s(c)); add("get", (c) => M0.get(c)); add("j2", (c) => j2(c).next().value);
const out: string[] = [];
for (const [k, f] of T) { let r; try { const v = f(); r = typeof v + " " + String(v); } catch (e) { r = (e as Error).name + " " + (e as Error).message; } out.push(k + ": " + r); }
if (out.length > 5) { var late = 3; } out.push("late " + (late! === undefined)); if (out.length < 5) { var never = 3; } out.push("never " + (never! === undefined));
console.log(out.join("\n"));
for (const c of [false, true]) j1(c).then((v) => console.log("j1 " + c + " " + v));
{
  class P { r: any; constructor(c: boolean) { if (c) { var w = 3; } this.r = w === undefined; } }
  class Q { r: any; constructor(c: boolean) { let x: any = "s"; if (c) x = 3; this.r = x + 1; } }
  class R extends P { q: any; constructor(c: boolean) { super(c); if (c) { var z: any = "s"; } else { var z: any = 3; } this.q = z + 1; } }
  function f(c: boolean): any { return [new P(c).r, new Q(c).r, new R(c).q].join(); }
  function lc(n: number): any { var w: any = "s"; let r = ""; for (let i = 0; i < n; i++) { r += w + 1; if (i > 0) { var w: any = 3; } } return r + w; }
  function lc2(n: number): any { var w: any = "s"; let r = ""; for (let i = 0; i < n; i++) { r += w === "s"; var w: any = 3; } return r + (w === "s"); }
  function lc3(n: number): any { let r = 0; for (let k = 0; k < 2; k++) { for (let i = 0; i < n; i++) { if (w === undefined) r += 0.5; else r += w; if (i > 1) { var w = i * 2; } } } return r; }
  console.log(f(false), f(true), lc(0), lc(1), lc(4), lc2(0), lc2(1), lc2(3), lc3(0), lc3(2), lc3(5));
}
{
  function a(): any { var a = [1]; let r = a.length; var a = [1, 2]; return r * 10 + a.length; }
  function b(): any { var a: any = "x"; let r = a.length; var a: any = [1, 2, 3]; return r * 10 + a.length; }
  function d(c: boolean): any { switch (c) { case true: var a = [1, 2]; default: return a!.length; } }
  function e(c: boolean): any { for (var i = 0; i < 2; i++) { if (c) var a = [i, 2, 3]; } return a!.length + i; }
  function f(n: any): any { var o: any = ""; for (var i = 0; i < 3; i++) o += i; for (var i = 5; i > 3; i--) o += i; for (var k of [1, 2]) o += k; for (var k of ["a"]) o += k; return o + i + k; }
  const fs: any = { a, b, d, e, f };
  for (const k in fs) for (const v of [false, true]) { let r; try { r = fs[k](v); } catch (e) { r = (e as Error).message; } console.log(k, v, r); }
}
