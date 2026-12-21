// uninitialised static fields: the value is undefined from the class's definition
const show = (tag: string, ...v: any[]): void => { console.log(tag, v.map((x) => typeof x + ":" + String(x)).join(" ")); };
class Top { static u; static a: any; static n: number; static s: string; }
show("top", Top.u, Top.a, Top.n, Top.s, Object.keys(Top), "n" in Top);
{
  class S { static u; static a: any; static n: number; static s: string; static b: boolean; }
  show("block", S.u, S.a, S.n, S.s, S.b, S.n === undefined, S.n + 1, Object.keys(S), "n" in S);
  S.n = 5; S.a = "w"; show("written", S.n, S.a, S.n * 2, Object.keys(S));
}
if (show.length > 0) { class I { static n: number; static m = 3; static z: any; } show("if", I.n, I.m, I.z, Object.keys(I)); }
try { class I { static n: number; } show("try", I.n); } finally { class J { static n: number; } show("finally", J.n); }
switch (1 as number) { case 1: class W { static n: number; } show("switch", W.n); }
function fn() { class F { static n: number; static m = 1; static z: any; } const r = [F.n, F.m, F.z, Object.keys(F)]; F.n = 9; return r; }
show("fn", ...fn()); show("fn2", ...fn());
function fnb() { { class F { static n: number; } const r = F.n; F.n = 9; return r; } }
show("fnblock", fnb(), fnb());
for (let i = 0; i < 3; i++) { class L { static n: number; static m = i; static get(): number { return this.n; } } show("loop", L.n, L.m, L.get()); L.n = i + 10; show("loop2", L.n, L.get()); }
function cls() { return class { static n: number; static m = 2; static z: any; }; }
const A = cls(), B = cls(); show("expr", A.n, A.m, A.z, Object.keys(A)); A.n = 4; show("expr2", A.n, B.n, cls().n);
const E = class { static n: number; static z: any; }; show("topexpr", E.n, E.z, Object.keys(E));
{ const E2 = class Named { static n: number; static get(): any { return Named.n; } }; show("blockexpr", E2.n, E2.get(), Object.keys(E2)); }
{
  class P { static #p: number; static #q = 4; static rd(): any { return [P.#p, P.#q].join("|") + typeof P.#p; } static wr(v: number): void { P.#p = v; } }
  show("private", P.rd()); P.wr(7); show("private2", P.rd());
}
{
  class Base { static n: number; static m: any; } class Derived extends Base { static k: any; static rd(): any { return super.n; } }
  show("inherit", Derived.n, Derived.m, Derived.k, Derived.rd(), Object.keys(Derived), "n" in Derived, Derived.hasOwnProperty("n"));
  Base.n = 3; show("inherit2", Derived.n, Derived.rd()); Derived.n = 4; show("inherit3", Derived.n, Base.n, Object.keys(Derived));
}
{
  class M { static n: number; static inc(): number { M.n = (M.n || 0) + 1; return M.n; } static rd(): any { return this.n; } static raw(): any { return M.n; } }
  show("method", M.rd(), M.raw()); M.inc(); M.inc(); show("method2", M.rd(), M.raw(), M.n);
}
{ class X { static x: any; static y = typeof X.x; static w: any; static { show("sblock", X.x, X.w, this.w); } } show("order", X.x, X.y, X.w, Object.keys(X)); }
{ class G { static ["a" + "b"]: any; static 5: any; static "q r": any; } show("keys", (G as any).ab, (G as any)[5], (G as any)["q r"], Object.keys(G)); }
{ class D { static n: number; } const d = Object.getOwnPropertyDescriptor(D, "n")!; show("desc", JSON.stringify(Object.keys(d)), d.value, d.writable, d.enumerable, d.configurable); }
{ class K { static n: number; static a: any; } const k: any = K; let t = 0; for (const q of ["n", "a"]) { show("dyn", k[q]); k[q] = ++t; } show("dyn2", K.n, K.a); }
