function make(k: string, Base: any = Object) { let n = 0; class A extends Base { #p = "p" + k; other: any; name() { return k + ++n; }
  get arrow() { return () => this.#p + k; } get arrow2() { return () => k + this.other.name(); } get arrow3() { return () => this.#p; } get plain() { return this.#p; } m() { return () => this.#p; } } return A as any; }
const A = make("a"), B = make("b"), D = make("d", B);
class S extends (B as any) { }  class S2 extends (B as any) { get sup() { return super.plain; } }
const t = (f: () => any) => { try { return String(f()); } catch (e: any) { return e.constructor.name + e.message; } };
for (const o of [new A(), new B(), new D(), new S(), new S2()] as any[]) { o.other = new A();
  console.log(t(() => o.arrow()), t(() => o.arrow2()), t(() => o.arrow3()), t(() => o.plain), t(() => o.m()()));
}
