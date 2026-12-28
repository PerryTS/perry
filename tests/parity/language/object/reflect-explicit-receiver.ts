// Reflect.get and Reflect.set with an explicit undefined receiver and with another receiver.
const o: any = { a: 1, get g() { return this; }, get s() { "use strict"; return this === undefined ? "undef" : typeof this; } }; const k: any = "g";
const t = (l: string, f: () => any) => { try { console.log(l, f()); } catch (e: any) { console.log(l, e.constructor.name, e.message); } };
t("get2", () => Reflect.get(o, k) === o); t("get undef", () => Reflect.get(o, k, undefined) === undefined); t("get undef v", () => Reflect.get(o, "s", undefined)); t("get null", () => Reflect.get(o, k, null) === null); t("get 5", () => Reflect.get(o, k, 5)); t("data", () => Reflect.get(o, "a", undefined));
t("proxy get", () => { const p = new Proxy(o, { get(_t, _k, r) { return r === undefined ? "undef" : r === p ? "p" : "other"; } }); return [Reflect.get(p, "x", undefined), Reflect.get(p, "x"), Reflect.get(p, "x", o)]; });
t("spread", () => (Reflect.get as any)(...[o, "s", undefined])); t("apply", () => Reflect.get.apply(null, [o, "s", undefined] as any)); t("val", () => { const g: any = Reflect.get; return [g(o, "s", undefined), g(o, k) === o]; });
class A { get c() { return this === undefined ? "undef" : "obj"; } } t("class", () => Reflect.get(A.prototype, "c", undefined)); t("class2", () => Reflect.get(new A(), "c", undefined));
t("set undef", () => Reflect.set({ a: 1 }, "a", 2, undefined)); t("set 2", () => { const q: any = { a: 1 }; return [Reflect.set(q, "a", 2), q.a]; });
t("set undef setter", () => { let th: any = "no"; const q = { set z(v: any) { th = this; } }; return [Reflect.set(q, "z", 1, undefined), th]; });
{ const P: any = { s: 0 }; const Base: any = { set s(v: any) { console.log("setter", v); }, get s() { return "getter"; } }; const c: any = Object.create(Base);
  t("rset", () => Reflect.set(P, "s", 5, c)); t("own", () => [Object.hasOwn(c, "s"), c.s, JSON.stringify(Object.getOwnPropertyDescriptor(c, "s"))]); t("then", () => { c.s = 6; return c.s; }); }
{ class Base { set s(v: any) { console.log("csetter", v); } get s() { return "cgetter"; } } class D extends Base {} const c: any = new D(); t("crset", () => Reflect.set({ s: 0 }, "s", 5, c)); t("cown", () => [Object.hasOwn(c, "s"), c.s, JSON.stringify(c)]); t("cthen", () => { c.s = 6; return c.s; }); const k2 = "s"; t("celem", () => { c[k2] = 7; return c[k2]; }); }
{ class Base { set s(v: any) { console.log("esetter", v); } get s() { return "egetter"; } } const c: any = new Base(); t("ers", () => Reflect.set({}, "s", 5, c)); t("eown", () => [Object.hasOwn(c, "s"), c.s]); Object.defineProperty(c, "q", { value: 1, writable: false }); t("eq", () => Reflect.set({}, "q", 5, c)); }
{ class Base { get s() { return "ogetter"; } } const c: any = new Base(); t("ro", () => Reflect.set({}, "s", 5, c)); t("ro2", () => { c.s = 6; return c.s; }); }
{ class G { set s(v: any) { console.log("gsetter", v); } get s() { return "gg"; } } const c: any = new G(); Object.defineProperty(c, "s", { value: 1, writable: true, enumerable: true, configurable: true }); t("dp", () => c.s); t("dp2", () => { c.s = 2; return c.s; }); }
class B1 { set s(v: any) { console.log("setter", v); } get s() { return "getter"; } } class D1 extends B1 {}
const a1: any = new D1(); console.log(Reflect.set({ s: 0 }, "s", 5, a1)); const ks = ["s"]; for (const k of ks) { console.log(a1[k]); a1[k] = 6; console.log(a1[k]); } console.log(a1.s, Object.hasOwn(a1, "s"));
class B2 { set s(v: any) { console.log("setter", v); } get s() { return "getter"; } }
const b: any = new B2(); console.log(Reflect.set({}, "s", 5, b)); for (const k of ks) { console.log(b[k]); b[k] = 6; console.log(b[k]); } console.log(b.s);
class B3 { get s() { return "getter"; } } const c: any = new B3(); Object.defineProperty(c, "s", { value: 1, writable: true }); console.log(c.s); c.s = 2; console.log(c.s);
class B4 { get s() { return "getter"; } } const d: any = new B4(); const R: any = Reflect; R["set"]({ s: 1 }, "s", 9, d); console.log(d.s); d.s = 2; console.log(d.s);
export {};
