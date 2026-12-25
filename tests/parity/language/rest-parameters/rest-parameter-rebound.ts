// A rest parameter names the fresh array of its call; an array assigned to it
// later is another object (ECMA-262 10.2.11, 8.6.3 BindingRestElement).
class N { who = "N"; tag = 1; }
class V { tag = 2; who = "V"; }
const show = (label: string, v: any) =>
  console.log(label, Array.prototype.map.call(v, (e: any) => (e && e.who ? e.who + e.tag : String(e))).join(","));

const lit: any[] = [new V()];
function f(...p: any[]) { if (p.length === 0) p = lit; return p; }
show("assigned", f(new N(), new N())); show("assigned", f()); show("lit", lit);

function reuse(...p: any[]) { const had = p; p = [new V(), ...p]; had.push(new V()); return [...p, ...had]; }
show("reuse", reuse(new N()));

function beside(a: any, ...p: any[]) { p = [a]; return [...(arguments as any), ...p]; }
show("arguments beside", beside(new N(), new V()));

function late(...p: any[]) {
  const read = () => p.map((e: any) => e.who).join("");
  const set = () => { p = [new V(), new V()]; };
  const r = [read()]; set(); r.push(read()); p = [new N()]; r.push(read());
  return r.join("/");
}
console.log("captured", late(new N()), late());

function pattern(...[a, b = a, ...c]: any[]) { c = c.length ? c : [a]; return [a, b, ...c]; }
show("pattern", pattern(new N())); show("pattern", pattern(new N(), new V(), new V()));

function byDefault(...p: any[]) { const g = (q: any = p[0], n: any = p.length) => [q, n]; const x = g(); p = [new V()]; return [...x, ...g()]; }
show("default", byDefault(new N(), new N()));

const arrow = (...p: any[]) => { for (const e of p) if (e.tag === 1) { p = [new V()]; } return p; };
show("arrow", arrow(new N(), new N())); show("arrow", arrow(new V()));

function* gen(...p: any[]): any { yield p[0]; p = [new V()]; yield p[0]; yield* p; }
show("generator", [...gen(new N())]);
async function later(...p: any[]) { const x = p[0]; await null; p = [new V(), x]; await null; return p; }

class C {
  own: any;
  constructor(...p: any[]) { if (p.length === 0) p = [new V()]; this.own = p; }
  m(...p: any[]) { if (p.length === 0) p = this.own; return p; }
  static s(...p: any[]) { if (p.length === 0) p = [new V()]; return p; }
  get g() { return (...p: any[]) => { p = p.concat(this.own); return p; }; }
}
class D extends C { constructor(...p: any[]) { if (p.length > 1) p = p.slice(1); super(...p); } }
const c = new C(new N()), d = new D(new N(), new V());
show("constructor", c.own); show("constructor", new C().own); show("derived", d.own);
show("method", c.m()); show("method", d.m(new N())); show("static", C.s()); show("static", C.s(new N())); show("getter", c.g(new V()));

function store(...p: any[]) { p[0] = new V(); const q = p; p = []; p[0] = new N(); return [...q, ...p]; }
show("store", store(new N(), new N()));
function count(...p: any[]) { let n = 0; while (p.length) { p = p.slice(1); n++; } return n; }
console.log("count", count(1, 2, 3), count());
function swap(...p: any[]) { [p] = [[new V(), ...p]]; ({ p } = { p: p.reverse() }); return p; }
show("destructured", swap(new N()));
function forward(...p: any[]): any { if (p.length > 3) return p; p.push(new V()); return forward(...p); }
show("forward", forward(new N()));
show("call", f.call(null, new N())); show("apply", f.apply(null, [new V(), new N()] as any)); show("bind", f.bind(null, new N())(new V()));
show("reflect", Reflect.apply(f, null, [])); show("construct", (Reflect.construct(C, []) as any).own);
show("callback", [new N(), new V()].map((...p: any[]) => { p = [p[0], p[1]]; return p[0]; }));
later(new N()).then((r) => { show("async", r); show("lit", lit); });
