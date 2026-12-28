function make(tag: string) {
  const Outer = class {
    #x = tag; #m() { return "m" + this.#x; } get #g() { return "g" + this.#x; } static #s = "s" + tag;
    build() {
      const Inner = class { r(o: any) { return [#x in o, o.#x, o.#m(), o.#g].join(); } get a() { return (o: any) => o.#x; } static st(o: any) { return o.#x; }
        w(o: any, v: string) { o.#x = v; return o.#x; } stat(C: any) { return C.#s; } };
      return Inner;
    }
    direct() { return class { r(o: any) { return o.#x; } deep() { return class { z = 1; r(o: any) { return this.z + o.#m(); } }; } }; }
  };
  return Outer;
}
const A: any = make("a"), B: any = make("b"); const a = new A(), b = new B();
const t = (f: () => any) => { try { return String(f()); } catch (e: any) { return e.constructor.name; } };
for (const [n, h, o, C] of [["aa", a, a, A], ["ab", a, b, B], ["ba", b, a, A], ["bb", b, b, B]] as any[]) {
  const I = h.build(), i = new I(), D = h.direct(), d = new D(), Z = d.deep(), z = new Z(); const k = "r";
  console.log(n, t(() => i.r(o)), t(() => i[k](o)), t(() => i.a(o)), t(() => I.st(o)), t(() => i.w(o, "w")), t(() => i.stat(C)), t(() => d.r(o)), t(() => d[k](o)), t(() => z.r(o)), t(() => z[k](o)), t(() => i.r.call(null, o)));
}
