// ECMA-262 10.1.8.1 steps 3-7: a lookup that ends at a class prototype's own member gives what that property holds,
// also an accessor that a definition under an unknown key (10.1.6.3) put there, before or after the first lookup.
const U: any = (globalThis as any)["JS" + "ON"];
function k(s: string): string { return U.parse(U.stringify(s)); } // unknown key
function show(tag: string, v: any) { console.log(tag, typeof v === "function" ? "fn:" + v.name : String(v)); }
class A1 {} class B1 extends A1 {}
Object.defineProperty(B1.prototype, k("constructor"), { get() { return "g1"; }, configurable: true });
show("read", (new B1() as any).constructor);
class A2 { m(): any { return "A2.m"; } } class B2 extends A2 { m(): any { return "B2.m"; } }
show("call before", new B2().m());
Object.defineProperty(B2.prototype, k("m"), { get() { return () => "g2"; }, configurable: true });
show("call after", new B2().m());
class A3 { m(): any { return "A3.m"; } } class B3 extends A3 { m(): any { return "B3.m"; } }
class C3 extends B3 { read(): any { return super.m; } call(): any { return (super.m as any)(); } }
Object.defineProperties(B3.prototype, { [k("m")]: { get() { return () => "g3"; }, configurable: true } });
show("super call", new C3().call()); show("super read", typeof new C3().read());
class A4 { m(): any { return "A4.m"; } } class B4 extends A4 { m(): any { return "B4.m"; } }
Reflect.defineProperty(B4.prototype, k("m"), { get() { return "g4"; }, set(v: any) { console.log("set4", v); }, configurable: true });
{ const o: any = new B4(); o.m = 5; show("store", o.m); o.m += "z"; show("compound", Object.keys(o).length); }
class A5 { get g(): any { return "A5.g"; } set s(v: any) { console.log("A5.s", v); } }
class B5 extends A5 { get g(): any { return "B5.g"; } set s(v: any) { console.log("B5.s", v); } }
show("getter before", new B5().g); (new B5() as any).s = 1;
(B5.prototype as any).__defineGetter__(k("g"), function () { return "g5"; });
(B5.prototype as any).__defineSetter__(k("s"), function (v: any) { console.log("set5", v); });
show("getter after", new B5().g); (new B5() as any).s = 2;
class A6 { m(): any { return "A6.m"; } } class B6 extends A6 { m(): any { return "B6.m"; } }
for (const P of [A6.prototype, B6.prototype]) Object.defineProperty(P, k("m"), { get() { return () => (P === B6.prototype ? "own6" : "up6"); }, configurable: true });
show("both", new B6().m()); show("both parent", new A6().m());
delete (B6.prototype as any).m; show("both, own deleted", new B6().m());
class A7 { m(): any { return "A7.m"; } } class B7 extends A7 { m(): any { return "B7.m"; } }
Object.defineProperty(B7.prototype, k("m"), { get() { return "g7"; }, configurable: true });
show("lookup", (new B7() as any).__lookupGetter__("m").call(null));
