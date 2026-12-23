// A class member that names a `let` or `const` declared after the class: the
// value once the declaration has run, a ReferenceError before.
function t(name: string, f: () => any) {
  try {
    console.log(name, f());
  } catch (e: any) {
    console.log(name, e.name + ": " + e.message);
  }
}

// ---- valid programs: the member runs, or its closure is called, afterwards ----
t("arrow field", () => { class K { m = () => s; } const k = new K(); const s = "b"; return k.m(); });
t("arrow field, number", () => { class K { m = () => s + 1; } const k = new K(); const s = Number("3"); return k.m(); });
t("arrow field, let", () => { class K { m = () => s; } const k = new K(); let s = "b"; const r = k.m(); s = "c"; return r + k.m(); });
t("arrow field, function value", () => { class K { m = () => helper(2); } const k = new K(); const helper = (n: number) => n * 2; return k.m(); });
t("arrow field, null and undefined", () => { class K { m = () => [a, b]; } const k = new K(); const a = null, b = undefined; return String(k.m().map(String)); });
t("constructor closure", () => { class K { f: any; constructor() { this.f = () => s; } } const k = new K(); const s = "b"; return k.f(); });
t("method closure", () => { class K { m() { return () => s; } } const f = new K().m(); const s = "b"; return f(); });
t("two instances", () => { class K { m() { return s; } f = () => s; } const a = new K(); const s = "b"; const b = new K(); return a.m() + a.f() + b.m() + b.f(); });
t("member assigns", () => { class K { inc = () => ++n; set(v: number) { n = v; } } const k = new K(); let n = 1; k.inc(); n += 10; k.set(k.inc() * 2); return n; });
t("member assigns a pattern", () => { class K { set = (o: any) => { ({ a, x: b = 7 } = o); [c] = [a + b]; }; } const k = new K(); let a = 0, b = 0, c = 0; k.set({ a: 1 }); return [a, b, c].join(); });
t("function name", () => { class K { set = () => { f = () => 0; }; } const k = new K(); let f: any = null; k.set(); return f.name; });
t("no receiver", () => { class K { m = () => f(); } const k = new K(); let f: any = null; f = function (this: any) { return this === undefined; }; return k.m(); });
t("made in a function", () => { function make() { return new (class { m = () => s; })(); } const k = make(); const s = "b"; return k.m(); });
t("subclass", () => { class A { m = () => s; } class B extends A {} const b = new B(); const s = "b"; return b.m(); });
t("block", () => { let r = ""; for (let i = 0; i < 2; i++) { class K { m = () => s; } const k = new K(); const s = "b" + i; r += k.m(); } return r; });
t("destructured", () => { class K { m = () => p + q; } const k = new K(); const { p, r: [q] } = { p: 1, r: [2] }; return k.m(); });
t("shadowed parameter", () => { class K { m = (s: string) => s; } const k = new K(); const s = "b"; return k.m("a") + s; });
t("static getter makes it", () => { class K { static made: any; static get instance() { return (K.made ??= new K()); } m = () => s; } const k = K.instance; const s = "b"; return k.m(); });
t("loop, member assigns", () => { const r: any[] = []; for (let i = 0; i < 3; i++) { class K { set() { s += 10; } get() { return s; } } const k = new K(); let s = i; k.set(); r.push(s, k.get()); } return r.join(); });
t("loop, declared before", () => { const r: any[] = []; for (let i = 0; i < 3; i++) { let s = i; class K { set() { s += 10; } } const k = new K(); k.set(); r.push(s); } return r.join(); });
{
  class K { m = () => s; }
  const k = new K();
  const s = "module block";
  t("module block", () => k.m());
}

// ---- the member runs in the dead zone ----
t("method", () => { class K { m() { return s; } } const r = new K().m(); const s = "b"; return r; });
t("method-num", () => { class K { m() { return s + 1; } } const r = new K().m(); const s = 1; return r; });
t("method-let-mut", () => { class K { m() { return s; } } const r = new K().m(); let s = "b"; s = "c"; return r; });
t("ctor", () => { class K { v: any; constructor() { this.v = s; } } const r = new K().v; const s = "b"; return r; });
t("class-expr", () => { const K = class { m() { return s; } }; const r = new K().m(); const s = "b"; return r; });
t("static-method", () => { class K { static m() { return s; } } const r = K.m(); const s = "b"; return r; });
t("static getter", () => { class K { static get m() { return s; } } const r = K.m; const s = "b"; return r; });
t("destructured getter", () => { class K { static get m() { return s; } } const { m } = K; const s = "b"; return m; });
t("getter", () => { class K { get m() { return s; } } const r = new K().m; const s = "b"; return r; });
t("arrow-field-early", () => { class K { m = () => s; } const r = new K().m(); const s = "b"; return r; });
t("shadow-outer", () => { const s = "outer"; return s + (() => { class K { m() { return s; } } const r = new K().m(); const s = "b"; return r; })(); });
t("method-store", () => { class K { m() { s = "x"; } } new K().m(); let s = "b"; return s; });
t("sub-class", () => { class A { m() { return s; } } class K extends A {} const r = new K().m(); const s = "b"; return r; });
t("typeof", () => { class K { m() { return typeof s; } } const r = new K().m(); const s = "b"; return r; });
t("private", () => { class K { #m() { return s; } n() { return this.#m(); } } const r = new K().n(); const s = "b"; return r; });
t("instance-early-both", () => { class K { m() { return s; } } const k = new K(); let r = ""; try { r = String(k.m()); } catch (e: any) { r = e.name; } const s = "b"; return r + k.m(); });
t("static block", () => { class K { static v: any; static { K.v = s; } } const s = "b"; return K.v; });
t("static field", () => { class K { static v = s; } const s = "b"; return K.v; });
t("instance field", () => { class K { v = s; } const r = new K().v; const s = "b"; return r; });
t("static instance", () => { class K { static k = new K(); v = s; } const s = "b"; return K.k.v; });
t("inside the initializer", () => { class K { m() { return s; } } const s: any = new K().m(); return s; });

// ---- only defined before the declaration ----
t("declared before use", () => { class K { m() { return s; } static f = () => s; } const s = "b"; return new K().m() + K.f(); });
t("object literal", () => { const o = { m: () => s }; const s = "b"; return o.m(); });

async function main() {
  class K { m = () => s; tick = () => console.log("timer", s); }
  const k = new K();
  setTimeout(k.tick, 1);
  await 0;
  const s = "b";
  console.log("async", k.m());
}
main();
