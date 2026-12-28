// A for-in over a class instance visits its own enumerable keys and what the
// program added to its class chain, never a method or `constructor` (ECMA-262
// 14.7.5.9, 15.7.14), until a definition, a delete or a new prototype says so.
const out: string[] = [];
function keysOf(o: any): string { const r: string[] = []; for (const k in o) r.push(k); return r.join(","); }
class A { x = 1; y: any = null; m() { return "A.m"; } get g() { return 7; } copy(s: any) { for (const k in s) { (this as any)[k] = s[k]; } return this; } }
class B extends A { z = 3; n() { return "B.n"; } }
// 1 born members are not visited
out.push("1 " + keysOf(new B()));
// 2 copy loop keeps the constructor and the methods
{ const d: any = new B(); d.copy(new B()); out.push("2 " + (d.constructor === B) + " " + d.m() + " " + d.n() + " " + (Object.getOwnPropertyNames(d).join(","))); }
// 3 own field named like a method / like constructor is visited and copied
{ const s: any = new B(); s.m = () => "own"; s.constructor = 5; const d: any = new B(); d.copy(s); out.push("3 " + keysOf(s) + " | " + d.m() + " " + d.constructor); }
// 4 a define makes a born method enumerable: visited, copied as own
{ class C { p = 1; meth() { return "C.meth"; } } Object.defineProperty(C.prototype, "meth", { enumerable: true });
  const s: any = new C(); const d: any = {}; for (const k in s) d[k] = s[k]; out.push("4 " + keysOf(s) + " | " + Object.keys(d).join(",")); }
// 5 a define with a descriptor copied from another prototype (the three.js form): enumerable stays false
{ class S { get v() { return 1; } w() { return 2; } } class T { q = 0; }
  const ds: any = Object.getOwnPropertyDescriptors(S.prototype);
  for (const key in ds) { if (Object.getOwnPropertyDescriptor(T.prototype, key) === undefined && ds[key].get !== undefined) Object.defineProperty(T.prototype, key, ds[key]); }
  const t: any = new T(); out.push("5 " + keysOf(t) + " " + t.v + " " + (t.constructor === T) + " " + typeof t.w + " " + Object.getOwnPropertyNames(T.prototype).join(",")); }
// 6 enumerable accessor defined on the prototype is visited
{ class E { a = 1; } Object.defineProperty(E.prototype, "acc", { get() { return 9; }, enumerable: true, configurable: true });
  const e: any = new E(); const d: any = {}; for (const k in e) d[k] = e[k]; out.push("6 " + keysOf(e) + " | " + JSON.stringify(d)); }
// 7 assignment on the prototype (enumerable) and on a superclass prototype
{ class P { a = 1; } class Q extends P { b = 2; } (P.prototype as any).pp = "pp"; (Q.prototype as any).qq = "qq"; out.push("7 " + keysOf(new Q())); }
// 8 assignment to an existing method on the prototype keeps it non-enumerable
{ class R { a = 1; f() { return 1; } } (R.prototype as any).f = function () { return 2; }; const r: any = new R(); out.push("8 " + keysOf(r) + " " + r.f()); }
// 9 key under a computed name from the environment
{ class U { a = 1; f() { return "f"; } } const u: any = new U(); const kk = String(process.env.FOR_IN_KEY || "f"); u[kk] = "shadow"; const d: any = new U(); for (const k in u) d[k] = u[k]; out.push("9 " + keysOf(u) + " | " + d.f); }
// 10 delete inside the loop, then the read goes up the chain
{ class V { a = 1; b = 2; f() { return "f"; } } const v: any = new V(); v.f = "own"; const seen: string[] = []; for (const k in v) { if (k === "a") delete v.f; seen.push(k + "=" + (typeof v[k])); } out.push("10 " + seen.join(",")); }
// 12 clone through this.constructor after a copy loop
{ class M { c = 1; clone(): any { return new (this.constructor as any)().copyFrom(this); } copyFrom(s: any) { for (const k in this) { if ((this as any)[k] !== undefined && s[k] !== undefined) (this as any)[k] = s[k]; } return this; } }
  class N extends M { d = 2; } const n: any = new N(); n.c = 5; const n2 = n.clone(); out.push("12 " + (n2 instanceof N) + " " + n2.c + " " + n2.d + " " + (n2.constructor === N)); }
// 13 setPrototypeOf an instance onto an object with enumerable keys
{ class X { a = 1; } const x: any = new X(); Object.setPrototypeOf(x, { extra: 1, fn() {} }); out.push("13 " + keysOf(x)); }
// 14 class with a computed method name and a static
{ const nm = "dyn"; class Y { a = 1; [nm]() { return 1; } static s = 1; } out.push("14 " + keysOf(new Y()) + " | " + keysOf(Y)); }
// 15 instance handed to code that defines an enumerable own `constructor`
{ class Z { a = 1; } const z: any = new Z(); const fn: any = (o: any, k: string) => Object.defineProperty(o, k, { value: 42, enumerable: true }); fn(z, "constructor"); const d: any = {}; for (const k in z) d[k] = z[k]; out.push("15 " + keysOf(z) + " " + d.constructor); }
// 16 members assigned to an old-style function's prototype are visited
{ const F: any = function (this: any) { this.a = 1; }; F.prototype.fm = function () { return 1; }; class G extends F { b = 2; gm() { return 2; } }
  const g: any = new G(); const d: any = {}; for (const k in g) d[k] = 1; out.push("16 " + keysOf(g) + " | " + Object.keys(d).join(",")); }
// 17 a method deleted and stored again is enumerable
{ class H { a = 1; m() { return 1; } } delete (H.prototype as any).m; (H.prototype as any).m = () => 2; const d: any = {}; for (const k in new H()) d[k] = 1; out.push("17 " + Object.keys(d).join(",") + " " + d.m); }
// 18 made enumerable between two loops, by a descriptor changed after its birth
{ class I { a = 1; m() { return 1; } } const walk = (o: any) => { const d: any = {}; for (const k in o) d[k] = 1; return d; };
  const e: any = { configurable: true, enumerable: false }; const i = new I(); Object.defineProperty(I.prototype, "m", e); const d1 = walk(i); e.enumerable = 1; Object.defineProperty(I.prototype, "m", e);
  const d2 = walk(i); out.push("18 " + d1.m + " " + d2.m + " " + (Object.getOwnPropertyDescriptors(I.prototype) as any).m.enumerable); }
// 19 an enumerable accessor of the prototype is a key of the copy
{ class J { a = 1; } Object.defineProperty(J.prototype, "late", { enumerable: true, get() { return 3; } }); const d: any = {}; for (const k in new J()) d[k] = { k }; const v: any = d["late"]; out.push("19 " + (v ? v.k : "absent")); }
console.log(out.join("\n"));
