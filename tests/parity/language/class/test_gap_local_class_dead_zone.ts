// A class used before its declaration throws, and later uses of other bindings
// before their declaration still throw.
const p = (name: string, k: () => any) => { try { console.log(name, String(k())); } catch (e) { console.log(name, String(e)); } };
const late = (n: number) => { const k = () => q; if (n) k(); let q = 1; return q; };
const f = [
  (n: number) => { class D { m() { return C.v; } } const early = n ? new D().m() : 0; class C { static v = n; } return [early, new D().m()]; },
  (n: number) => { class D { m() { return new C().v; } } const early = n ? new D().m() : 0; class C { v = n; } return [early, new D().m()]; },
  (n: number) => { class D { m() { return C.s(); } } const early = n ? new D().m() : 0; class C { static s() { return n; } } return [early, new D().m()]; },
  (n: number) => { class D { m() { return (C as any).none; } } const early = n ? new D().m() : 0; class C { static s() { return n; } } return [early, new D().m()]; },
  (n: number) => { const g = () => C.v; const early = n ? g() : 0; class C { static v = n; me() { return C; } } class D { m() { return C; } } return [early, g(), new D().m() === C]; },
  (n: number) => { class D { m() { C.v = 5; return C.v; } } const early = n ? new D().m() : 0; class C { static v = n; } return [early, new D().m()]; },
  (n: number) => { class D { m() { return [1].map(() => new C(2).v); } } const early = n ? new D().m() : 0; class C { v; constructor(a: number) { this.v = a + n; } } return [early, new D().m()]; },
  (n: number) => { class D { get x() { return C?.v; } } const early = n ? new D().x : 0; class C { static v = n; } return [early, new D().x]; },
  (n: number) => { class A { m() { return C; } } const early = n ? g() : 0; class C { static v = n; } function g() { return C.v; } return [early, g(), new A().m() === C]; },
  (n: number) => { class A { m() { return C; } } const early = n ? g() : 0; class C { v = n; } function g() { return new C().v; } return [early, g(), new A().m() === C]; },
  (n: number) => { class A { m() { return C; } } const early = n ? g() : 0; class C { static s() { return n; } } function g() { class E extends C {} return E.s(); } return [early, g(), new A().m() === C]; },
];
f.forEach((g, i) => { for (const n of [0, 1, 0]) { p("use " + i, () => g(n)); p("late", () => late(1)); } });
export {};
