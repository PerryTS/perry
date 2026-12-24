// An instance that never leaves its function is kept as plain values. A
// constructor parameter that a closure shares keeps its value there too.
class Default { e: any; constructor(n = 1) { const m = () => n; this.e = m(); } }
const d1 = new Default(2), d2 = new Default(); console.log("default", d1.e, d2.e);

class Assigned { e: any; constructor(n: number) { n++; const m = () => n; this.e = m(); } }
const a = new Assigned(2); console.log("assigned", a.e);

class Written { e: any; constructor(n: number) { const m = () => { n += 5; return n; }; this.e = [m(), n, m()].join(); } }
const w = new Written(2); console.log("written by the closure", w.e);

class Two { e: any; constructor(p = 1, q = p + 1) { const m = () => p + q; this.e = m(); } }
const t1 = new Two(), t2 = new Two(5), t3 = new Two(5, 1); console.log("two", t1.e, t2.e, t3.e);

class Base { e: any; constructor(n = 1) { const m = () => n; this.e = m(); } }
class Implicit extends Base {} class Explicit extends Base { constructor(k?: number) { super(k); } }
const i = new Implicit(3), i0 = new Implicit(), x = new Explicit(4);
console.log("inherited", i.e, i0.e, x.e);

class Text { e: any; constructor(s = "none", o: any = { v: s }) { const m = () => s + o.v; s += "!"; this.e = m(); } }
let text = ""; for (let k = 0; k < 3; k++) { const y = new Text("s" + k); text += y.e + " "; } console.log("loop", text);

class Tree { a; e; constructor(n = 1, w: any = "root") { const m = (s: string) => n > 0 ? new Tree(n - 1, s) : w; this.a = n > 0 ? new Tree(n - 1, "a") : 1; this.e = m("e"); } }
const r: any = new Tree(2); console.log("recursive", r.e.e.e, r.a.a.a);

function inside(k: number) { const z = new Default(k), z0 = new Assigned(k); return [z.e, z0.e].join(); }
console.log("function", inside(7), inside(8));

class Outer { w: any; constructor(k = 2) { const p = new Default(k), z = new Default(); const m = () => k + p.e; this.w = m() + z.e; } }
const o1 = new Outer(), o2 = new Outer(7); console.log("nested", o1.w, o2.w);

class Options { url: string; constructor(base: string, opts: any = {}) { const join = (p: string) => base + (opts.prefix ?? "") + p; this.url = join("/a"); } }
const u = new Options("http://h", { prefix: "/v1" }), u0 = new Options("http://h"); console.log("options", u.url, u0.url);

class List { items: number[]; constructor(limit = 3) { this.items = [1, 2, 3, 4, 5].filter((v) => v <= limit); } }
const l = new List(2), l0 = new List(); console.log("filter", l.items.length, l0.items.length);

// The same in a body of its own: a closure, a callback, a nested function, a
// method, a generator.
const arrow = (k?: number) => { const z = new Default(k); return z.e; };
const steps = () => { const z = new Written(1); return z.e; };
const kin = () => { const z = new Implicit(6); return z.e; };
function around() { function within() { const z = new Text("w"); return z.e; } return within(); }
class Holder { read(k?: any) { const z = new Assigned(k); return z.e; } }
function* gen() { const z = new Default(3); yield z.e; const y = new Assigned(3); yield y.e; }
console.log("bodies", arrow(5), steps(), kin(), around(), new Holder().read(1), [...gen()].join());
console.log("callback", [1, 2].map((k) => { const z = new Two(k, k); return z.e; }).join());
