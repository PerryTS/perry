// An arrow in a field, a constructor or a static block reads `super` from its
// class, whatever else it captures (#18014).
class A { v() { return 1; } static sv() { return "A.sv"; } get g() { return "Ag"; } }
const T = (n: string, f: () => any) => { try { console.log(n, f()); } catch (e: any) { console.log(n, e.name, e.message); } };
T("method", () => { const s = 4; class B extends A { v = () => super.v() + s; } return new B().v(); });
T("getter", () => { const s = 4; class B extends A { q = () => super.g + s; } return new B().q(); });
T("static", () => { const s = 4; class B extends A { static q = () => super.sv() + s; } return B.q(); });
T("static bare", () => { class B extends A { static q = () => super.sv(); } return B.q(); });
T("nested", () => { const s = 4; class B extends A { v = () => [1].map(() => super.v() + s)[0]; } return new B().v(); });
T("object capture", () => { const s = { z: 7 }; class B extends A { q = () => super.v() + s.z; } return new B().q(); });
T("class capture", () => { class Z { v() { return "Z"; } } class Y { static k = 3; } const s: any = [Y]; class B extends A { q = () => super.v() + s[0].k; } return new B().q(); });
T("captured class", () => { let Y: any = class Y0 { v() { return "wrong"; } }; class B extends A { q = () => { const r = super.v(); return r + typeof Y; }; } Y = class Y1 {}; return new B().q(); });
T("detached", () => { const s = 4; class B extends A { v = () => super.v() + s; } const { v } = new B(); return v(); });
T("evaluated twice", () => { const mk = (s: number) => class extends A { v = () => super.v() + s; }; return new (mk(1))().v() + "," + new (mk(10))().v(); });
// @ts-ignore
T("set", () => { const s = 4; class B extends A { q = () => { super.z = s; return (this as any).z; }; } return new B().q(); });
T("async", () => { const s = 4; class B extends A { q = async () => { await 1; return super.v() + s; }; } new B().q().then((r) => console.log("async", r)); return "started"; });
T("subclass", () => { const s = 4; class B extends A { v = () => super.v() + s; } class C extends B { w = () => (this as any).v() + s; } return new C().w(); });
T("field value", () => { const s = 4; class B extends A { q = super.v() + s; } return new B().q; });
T("ctor arrow", () => { const s = 4; class B extends A { q: any; constructor(p: any) { super(); this.q = () => super.v() + p + s; } } return new B(5).q(); });
T("ctor arrow bare", () => { class B extends A { q: any; constructor(p: any) { super(); this.q = () => super.v() + p; } } return new B(5).q(); });
T("ctor default", () => { const s = 4; class B extends A { q: any; constructor(p = () => super.v() + s) { super(); this.q = p; } } return new B().q(); });
T("ctor pattern default", () => { const s = 4; class B extends A { q: any; constructor({ p = () => super.v() + s } = {} as any) { super(); this.q = p; } } return new B().q(); });
T("ctor default with a parameter", () => { const s = 4; class B extends A { q: any; constructor(p: any, r = () => super.v() + p + s) { super(); this.q = r; } } return new B(5).q(); });
T("ctor default in a method", () => { class M extends A { m() { const u = super.v(); const s = 4; class C extends A { q: any; constructor(p = () => super.v() + s) { super(); this.q = p; } } return new C().q() + u; } } return new M().m(); });
T("static block", () => { const s = 4; let r: any; class B extends A { static { r = () => super.sv() + s; } } return r(); });
T("object method", () => { const s = 4; const o = { __proto__: { v() { return 9; } }, v() { return (() => super.v() + s)(); } } as any; return o.v(); });
T("class expression", () => { class V { v() { return 1; } } const s = "b"; return new (class extends V { m = () => s + super.v(); })().m(); });
T("private field", () => { const s = 4; class B extends A { #v = () => super.v() + s; run() { return this.#v(); } } return new B().run(); });
T("home of the class, not of the instance", () => { const s = 4; class B extends A { v() { return 50; } q = () => super.v() + s; } class C extends B { v() { return 90; } } return new C().q(); });
// A class inside a member has its own `super`.
class Outer { v() { return 1; } static v() { return 2; } }
class Inner { v() { return 10; } static v() { return 20; } }
class Nest extends Outer {
  q = (() => { const u = () => super.v(); class C extends Inner { x = super.v(); y; constructor() { super(); this.y = super.v(); } static s = super.v(); static t; static { this.t = super.v(); } #p = super.v(); p() { return this.#p; } } const c = new C(); return [c.x, c.y, C.s, C.t, c.p(), u()].join(); })();
  r;
  constructor() { super(); const u = () => super.v(); class C extends Inner { x = super.v(); } this.r = [new C().x, u()].join(); }
  static { const u = () => super.v(); class C extends Inner { static s = super.v(); } console.log(C.s, u()); }
  m() { const u = super.v(); class C extends Inner { x = super.v(); y; constructor() { super(); this.y = super.v(); } static s = super.v(); } const c = new C(); return [c.x, c.y, C.s, u].join(); }
}
const b = new Nest(); console.log(b.q); console.log(b.r); console.log(b.m());
