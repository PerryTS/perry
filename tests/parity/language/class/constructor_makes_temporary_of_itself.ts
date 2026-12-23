// A constructor that makes a temporary of its own class, of a subclass, or of
// a class whose constructor makes one of the first; itself or in a closure.
class D { c: any; constructor(v: any) { if (typeof v === "string") { this.c = v; } else { const t = new D(String(v)); this.c = t.c; } } add() { const r = new D(this.c + 1); return r.c; } }
console.log(new D(5).c, new D("s").add());

class P { s: any; constructor(n: number) { if (n === 0) { this.s = "p"; } else { const t = new Leaf(n - 1); this.s = t.s + n; } } }
class Leaf extends P { constructor(n: number) { super(n); } }
class Plain extends P {}
console.log(new P(3).s, new Leaf(2).s, new Plain(1).s);

class M { v: any; constructor(n: number) { if (n <= 0) { this.v = "m"; } else { const t = new N(n - 1); this.v = t.v + "m"; } } }
class N { v: any; constructor(n: number) { if (n <= 0) { this.v = "n"; } else { const t = new M(n - 1); this.v = t.v + "n"; } } }
const m = new M(4), q = new N(3); console.log(m.v, q.v);

class Two { s = 0; constructor(n: number) { if (n > 0) { const l = new Two(n - 1), r = new Two(n - 2); this.s = l.s + r.s + 1; } } }
const two = new Two(10); console.log(two.s);

class Shared { v: any; next: any; later: any;
  constructor(d: any) {
    const twice = d * 2; this.v = [d, twice];
    this.next = () => { const t = new Shared(d + 1); return [t.v, d, twice].join(); };
    this.later = () => () => { const t = new Below(d + 1); return [t.v, d, twice].join(); };
  }
}
class Below extends Shared {}
const s1 = new Shared(4); console.log(s1.next(), s1.later()(), new Shared(1).next());
