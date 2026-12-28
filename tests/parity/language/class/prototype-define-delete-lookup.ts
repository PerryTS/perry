// ECMA-262 10.1.6.3: a definition creates or changes a property of a class prototype and removes none;
// only a delete (10.1.10) lets a lookup of the member go on to the parent.
function show(tag: string, v: any) { console.log(tag, typeof v === "function" ? "fn:" + v.name : String(v)); }
function unk(): any { return (globalThis as any)["JS" + "ON"]; }
const U: any = unk();
function k(s: string): string { return U.parse(U.stringify(s)); } // unknown key
class A1 { m() { return "A1.m"; } } class B1 extends A1 { m() { return "B1.m"; } }
Object.defineProperty(B1.prototype, "constructor", { get() { return 7; }, configurable: true });
show("1 acc known", (new B1() as any).constructor);
class A2 {} class B2 extends A2 {}
Object.defineProperty(B2.prototype, k("constructor"), { value: A2, configurable: true });
show("2 data unknown", (new B2() as any).constructor);
class A3 {} class B3 extends A3 {}
Object.defineProperty(B3.prototype, k("constructor"), { get() { return "g3"; }, configurable: true });
show("3 acc unknown", (new B3() as any).constructor);
class A4 { m() { return "A4.m"; } } class B4 extends A4 { m() { return "B4.m"; } }
delete (B4.prototype as any).m; delete (B4.prototype as any).constructor;
show("4 delete known", (new B4() as any).constructor); show("4m", new B4().m());
class A5 { m() { return "A5.m"; } } class B5 extends A5 { m() { return "B5.m"; } }
delete (B5.prototype as any)[k("m")]; delete (B5.prototype as any)[k("constructor")];
show("5 delete unknown", (new B5() as any).constructor); show("5m", new B5().m());
class A6 { m() { return "A6.m"; } } class B6 extends A6 { m() { return "B6.m"; } }
Reflect.deleteProperty(B6.prototype, "constructor"); Reflect.deleteProperty(B6.prototype, k("m"));
show("6 Reflect.delete", (new B6() as any).constructor); show("6m", new B6().m());
class A7 { m() { return "A7.m"; } } class B7 extends A7 { m() { return "B7.m"; } }
Object.defineProperty(B7.prototype, "m", { value: () => "def", configurable: true }); show("7 defined", new B7().m());
delete (B7.prototype as any).m; show("7 define then delete", new B7().m());
class A8 { m() { return "A8.m"; } } class B8 extends A8 { m() { return "B8.m"; } } class C8 { m() { return "C8.m"; } x() { return "C8.x"; } }
Object.defineProperty(B8.prototype, "y", { value: 1 }); Object.setPrototypeOf(B8.prototype, C8.prototype);
show("8 setPrototypeOf", (new B8() as any).constructor); show("8m", new B8().m()); show("8x", (new B8() as any).x());
class A9 { m() { return "A9.m"; } } class B9 extends A9 { m() { return "B9.m"; } }
Object.defineProperty(B9.prototype, "z", { value: 1 });
const eat: any = unk().parse('{"f":1}'); (function (p: any, key: string) { eat.f = p; delete eat.f[key]; })(B9.prototype, k("m"));
show("9 held by other code", new B9().m());
class A10 { m() { return "A10.m"; } } class B10 extends A10 { m() { return "B10.m"; } }
Object.assign(B10.prototype, { m() { return "assigned"; } }); Object.defineProperties(B10.prototype, { constructor: { value: A10, configurable: true } });
show("10 assign/defineProperties", (new B10() as any).constructor); show("10m", new B10().m());
class A11 { m() { return "A11.m"; } } class B11 extends A11 { m() { return "B11.m"; } }
Object.defineProperty(B11.prototype, "q", { value: 1 }); Object.freeze(B11.prototype);
show("11 frozen", (new B11() as any).constructor); show("11m", new B11().m());
function F12(this: any) {} function G12(this: any) {} G12.prototype = Object.create(F12.prototype);
show("12 old-style no own ctor", new (G12 as any)().constructor);
function F13(this: any) {} Object.defineProperty(F13.prototype, k("constructor"), { get() { return "g13"; }, configurable: true });
show("13 old-style acc unknown", new (F13 as any)().constructor);
function F14(this: any) {} Object.defineProperty(F14.prototype, "w", { value: 1 }); delete (F14.prototype as any).constructor;
show("14 old-style define+delete", new (F14 as any)().constructor);
class A15 {} class B15 extends A15 {}
const ds: any = Object.getOwnPropertyDescriptors(A15.prototype);
for (const key in ds) Object.defineProperty((new B15() as any).constructor.prototype, key, ds[key]);
show("15 copy loop", (new B15() as any).constructor);
