function make(k: string) {
  class C {
    #x = "x" + k; name = "n" + k;
    pub() { return k + this.#x; }
    get g() { return k + "g" + this.#x; }
    set g(v: any) { this.#x = v + k; }
    static s(o: C) { return k + ":" + o.pub() + o.g; }
    run(o: C) { const r = this.pub() + o.pub() + o.g; return r + this.pub() + k; }
    self(o: C) { let r = ""; try { r = o.boom(); } catch (e: any) { r = "caught " + e.message; } return r + o.pub() + k; }
    boom(): string { throw new Error(k + this.#x); }
    guard(): string { try { return this.boom(); } catch (e: any) { return "in " + e.message + this.pub() + this.#x; } finally { this.name += k; } }
    *gen(o: C): any { yield k + o.pub(); yield this.pub() + k; }
    nest(o: C) { return new (class Inner { #i = 1; go(p: C, q: C) { return [#x in p, p.#x, q.pub(), q.g].join(); } }).go(this, o); }
    cb(o: C) { return [1, 2].map((i) => i + k + o.pub() + this.pub()).join(); }
    rec(n: number, o: C): string { return n ? k + o.rec(n - 1, this) + this.#t() : "."; }
    #t() { return "t" + k + this.pub(); }
  }
  return C;
}
const A = make("a"), B = make("b"); const a = new A(), b = new B() as any;
const t = (f: () => any) => { try { return String(f()); } catch (e: any) { return e.constructor.name; } };
for (let i = 0; i < 2; i++) for (const [n, F, o, q] of [["aa", A, a, b], ["ab", A, b, a], ["ba", B, a, b], ["bb", B, b, a], ["abb", A, b, b], ["baa", B, a, a]] as any[]) {
  const p = F.prototype;
  console.log(n, t(() => F.s(o)), t(() => F.s.call(null, q)), t(() => p.run.call(o, q)), t(() => p.self.call(o, q)), t(() => p.guard.call(o)),
    t(() => [...p.gen.call(o, q)].join()), t(() => p.nest.call(o, q)), t(() => p.cb.call(o, q)), t(() => p.rec.call(o, 3, q)), o.pub(), q.pub(), o.name);
  o.g = n + i;
}
