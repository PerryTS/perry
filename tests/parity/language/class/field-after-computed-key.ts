// A computed-key field is an own property defined at its declaration. Every
// named field after it, and a subclass's, reads and writes its own value.
import { ImportedBase, ImportedTotal } from "./fixtures/computed_key_base.ts";

const local = Symbol("local");
const reg = Symbol.for("computed.key");
let seq = 0;
const key = (s: string) => s + ++seq;

class WellKnown { x = 1; [Symbol.toStringTag] = "Tag"; y = 2; sum() { return this.x + this.y; } }
class First { readonly [Symbol.toStringTag] = "F"; total = 0; add(n: number) { this.total += n; return this.total; } }
class Iter { [Symbol.iterator] = function* () { yield 1; }; y = 2; z = 3; sum() { return this.y + this.z; } }
class Local { x = 1; [local] = "L"; y = 2; sum() { return this.x + this.y; } }
class Joined { x = 1; ["k" + 1] = "K"; y = 2; z = 3; sum() { return this.x + this.y + this.z; } }
class Index { x = 1; [0] = "zero"; y = 2; sum() { return this.x + this.y; } }
class Several { [local] = "a"; x = 1; ["m" + 2] = "b"; [reg] = "c"; y = 2; [Symbol.toStringTag] = "d"; z = 3; sum() { return this.x + this.y * 10 + this.z * 100; } }
class Same { a = 1; ["a"] = 5; b = 2; ["b"] = 6; c = 3; sum() { return this.a + this.b * 10 + this.c * 100; } }
class Sub extends Local { z = 4; total() { return this.sum() + this.z; } }
class SubSub extends Sub { [reg] = "R"; w = 5; all() { return this.total() + this.w; } }
class SubImported extends ImportedBase { c = 30; all() { return this.a + this.b + this.c; } }
class Statics {
  static s = 1; static [reg] = "Q"; static t = 2; static ["u" + 1] = "U"; static v = 3;
  static sum() { return Statics.s + this.t + this.v; }
}
class Accessors {
  #n = 1; [Symbol.toStringTag] = "Acc"; m = 2;
  get n() { return this.#n; } set n(v: number) { this.#n = v; }
  get double() { return this.m * 2; } set double(v: number) { this.m = v / 2; }
  run() { this.n += 3; this.double = 10; return this.n + this.m + this.double; }
}
class Between {
  a = 1; one() { return this.a; } [local] = "B"; two() { return this.b; } b = 2; get [reg]() { return "G"; }
  c = 3; three() { return this.one() + this.two() * 10 + this.c * 100; }
}
class Private { #p = 1; [local] = "P"; #q = 2; r = 3; #s = 4; sum() { return this.#p + this.#q * 10 + this.r * 100 + this.#s * 1000; } }
class Declared { [local] = "D"; u: any; v?: number; w = 1; set(n: number) { this.u = n; this.v = n + 1; return [this.u, this.v, this.w].join("-"); } }
class Param { [local] = "C"; q = 5; n: number; label: string; constructor(n: number, label = "l") { this.n = n; this.label = label; } sum() { return this.q + this.n; } }
class Written { x = 1; [local] = "W"; n = 0; list: number[] = []; o: any = null; step(i: number) { this.n += i; this.n++; this.list.push(i); this.o = { i }; return this.n + this.list.length + this.o.i; } }
const Expression = class { x = 1; [local] = "E"; y = 2; sum() { return this.x + this.y; } };
const make = (tag: string) => class { [Symbol.toStringTag] = tag; y = 2; z = 3; sum() { return this.y + this.z; } };
const Made = make("one"), MadeAgain = make("two");
class Keyed { x = 1; [key("k")] = "once"; y = 2; sum() { return this.x + this.y; } }

const kept: any[] = [];
for (let i = 0; i < 3; i++) {
  const a = new WellKnown(), b = new First(), c = new Iter(), d = new Local(), e = new Joined(), f = new Index();
  console.log(a.sum(), a.x, a.y, b.add(5), b.add(i), b.total, c.sum(), c.y, c.z, d.sum(), d.y, e.sum(), e.z, f.sum(), f.y);
  const g = new Several(), h = new Same(), j = new Sub(), k = new SubSub(), l = new SubImported(), m = new ImportedBase();
  console.log(g.sum(), g.x, g.y, g.z, h.sum(), h.c, j.total(), j.z, k.all(), k.w, k.z, l.all(), l.b, l.c, l.base(), m.base(), m.b);
  const n = new Accessors(), o = new Between(), p = new Private(), q = new Declared(), r = new Param(i), s = new Written();
  console.log(n.run(), n.m, n.double, o.three(), o.b, o.c, p.sum(), p.r, q.w, q.u, q.set(i), q.u, r.sum(), r.n, r.label, s.step(i), s.step(2), s.n);
  const t = new Expression(), u = new Made(), v = new MadeAgain(), w = new Keyed(), x = new ImportedTotal();
  console.log(t.sum(), t.y, u.sum(), u.z, String(u), v.sum(), String(v), w.sum(), w.y, x.add(4), x.add(i), x.total);
  d.y += i; j.z = i; o.b--; s.n = 9;
  kept.push(a, b, c, d, e, f, g, h, j, k, l, m, n, o, p, q, r, s, t, u, v, w, x);
}
console.log(Statics.sum(), Statics.s, Statics.t, Statics.v, (Statics as any)[reg], (Statics as any).u1);
for (const o of kept.slice(23, 46)) {
  const names: string[] = [];
  for (const k in o) names.push(k);
  console.log(names.join(), Object.keys(o).join(), Reflect.ownKeys(o).map(String).join(), JSON.stringify(o));
  console.log(Object.values(o).map(String).join().slice(0, 60), JSON.stringify(Object.assign({}, o)), JSON.stringify({ ...o }));
}
const cloned: any = structuredClone(new Joined());
console.log(cloned.x, cloned.y, cloned.z, cloned.k1, Object.keys(cloned).join());
