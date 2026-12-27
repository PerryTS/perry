function make(k: string) {
  let n = 0;
  class P { #p = "p" + k; base() { return k + this.#p; } }
  class C extends P {
    #x = "x" + k;
    helper() { return k; }
    priv() { return this.#x; }
    get acc() { return k + this.#x; }
    set acc(v: any) { this.#x = v + k; }
    count() { return ++n; }
    sup() { return super.base(); }
    base() { return "over" + k; }
    nest() { return [1].map(() => k + this.#x)[0]; }
    run() { return [this.helper(), this.priv(), this.acc, this.count(), this.sup(), this.base(), this.nest()].join(); }
    set() { this.acc = "s"; return this.priv(); }
    has() { return k; }
    back(o: any) { return this.helper() + "/" + k + "/" + o.helper() + "/" + this.helper() + k; }
  }
  return C;
}
const A: any = make("a"), B: any = make("b"); const a = new A(), b = new B();
const t = (f: () => any) => { try { return String(f()); } catch (e: any) { return e.constructor.name; } };
for (const [n, f, o, q] of [["aa", a, a, b], ["ab", a, b, a], ["ba", b, a, b], ["bb", b, b, a]] as any[]) {
  console.log(n, t(() => f.run.call(o)), t(() => f.set.call(o)), t(() => f.back.call(o, q)), t(() => f.back.call(o, o)));
}
