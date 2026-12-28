// Private methods, getters and setters of a class evaluated more than once: own, inherited, through a link, static.
const tr = (f: () => any) => { try { return String(f()); } catch (e: any) { return "T:" + e.constructor.name; } };
function mk(t: string, B: any = Object) {
  return class K extends B {
    #m() { return "m" + t; }
    get #g() { return "g" + t; }
    set #w(v: any) { log.push("w" + t + v); }
    get #gs() { return "gs" + t; } set #gs(v: any) { log.push("gs" + t + v); }
    static #sm() { return "sm" + t; }
    static get #sg() { return "sg" + t; }
    static #sf = "sf" + t;
    own() { return [this.#m(), this.#g, this.#gs, typeof this.#m, this.#m === this.#m].join(); }
    set1(v: any) { this.#w = v; this.#gs = v; this.#gs += v; }
    static of(o: any) { return tr(() => o.#m()) + "," + tr(() => o.#g) + "," + tr(() => o.#gs) + "," + tr(() => o.#m.name); }
    static wo(o: any) { return tr(() => o.#w); }
    static sm(o: any) { o.#m = 1; }
    static sg(o: any) { o.#g = 1; }
    static has(o: any) { return [#m in o, #g in o, #w in o, #gs in o].join(); }
    static st() { return [K.#sm(), K.#sg, K.#sf].join(); }
    static stThis(this: any) { return tr(() => this.#sm()) + "," + tr(() => this.#sg) + "," + tr(() => this.#sf); }
    static opt(o: any) { return tr(() => o?.#g) + "," + tr(() => o?.#m()); }
    static cb(os: any[]) { return os.map((o) => tr(() => o.#g)).join(); }
  } as any;
}
const log: string[] = [];
const A = mk("a"), B = mk("b"), C = mk("c", A), D = mk("d", C);
class Plain extends (B as any) { extra = 1; }
const all: any = { A, B, C, D, Plain };
for (const n of Object.keys(all)) {
  const K = all[n], o = new K();
  console.log(n, "own", tr(() => o.own()), "st", tr(() => K.st()), "stThis", tr(() => K.stThis()));
  log.length = 0; console.log(n, "set", tr(() => o.set1("1")), log.join());
  for (const X of [A, B, C, D]) console.log(n, "of", X.of(o), X.has(o), X.wo(o), tr(() => X.sm(o)), tr(() => X.sg(o)), X.opt(o), X.opt(null));
  const link = Object.create(o);
  for (const X of [A, B, C, D]) console.log(n, "link", X.of(link), X.has(link), X.opt(link));
  console.log(n, "mixed", A.cb([o, new A(), {}, new B(), link, null, 5]));
  console.log(n, "call", tr(() => A.stThis.call(K)), tr(() => A.prototype.own.call(o)), tr(() => B.prototype.own.call(o)));
}
// A private method on an object a base constructor returns, and a class nested in a method.
class Ret { constructor(o: any) { return o; } }
const mr = (t: string) => class extends (Ret as any) { #p() { return "p" + t; } get #q() { return "q" + t; } static r(o: any) { return tr(() => o.#p()) + tr(() => o.#q); } } as any;
const R1 = mr("1"), R2 = mr("2");
for (const t of [{ a: 1 }, [1], () => 1, new Map(), Object.create(null), new Date(0), class {}] as any[]) { new R1(t); console.log(R1.r(t), R2.r(t)); new R2(t); console.log(R1.r(t), R2.r(t)); }
class Outer { #x = "ox"; #f() { return "of" + this.#x; }
  mk() { const s = this; return class In { #x = "ix"; #f() { return "if" + this.#x; } go() { return [this.#x, this.#f(), tr(() => (s as any).#x)].join(); } out() { return s.#f2(); } }; }
  #f2() { return this.#f() + "2"; } }
const ou = new Outer(), I1 = ou.mk(), I2 = ou.mk();
console.log(new I1().go(), new I2().go(), new I1().out(), new I2().out());
