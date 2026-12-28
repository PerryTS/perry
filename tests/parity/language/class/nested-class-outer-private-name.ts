// A class nested in a method reads the private names of the evaluation around it only.
function mk(k: any) { return class A { #x = k; m() { return class B { #y = 1; r(o: any) { return o.#x; } i(o: any) { return #x in o; } static t(o: any) { return o.#x; } }; } obj() { return { r(o: any) { return o.#x; } }; } arr() { return (o: any) => o.#x; } fn() { return function (o: any) { return o.#x; }; } }; }
const A = mk(1), B = mk(2); const a = new A(), b = new B();
const I = a.m(), J = b.m(); const i = new I(), j = new J();
for (const f of [() => i.r(a), () => i.r(b), () => j.r(a), () => j.r(b), () => i.i(a), () => i.i(b), () => j.i(a), () => j.i(b), () => I.t(a), () => I.t(b), () => J.t(b), () => a.obj().r(b), () => a.obj().r(a), () => a.arr()(b), () => a.fn()(b), () => a.fn()(a), () => b.fn()(b)]) { try { console.log(f()); } catch (e: any) { console.log(e.constructor.name, e.message); } }
function outer(k: string) {
  return class {
    #x = k;
    nest() {
      return new (class {
        field = (o: any) => #x in o;
        later() { return (o: any) => o.#x + k; }
        get reader() { return (o: any) => [o].map((v) => v.#x)[0]; }
      })();
    }
  };
}
const O1 = outer("1"), O2 = outer("2");
const o1 = new O1(), o2 = new O2(), n1 = o1.nest(), n2 = o2.nest();
for (const f of [() => n1.field(o1), () => n1.field(o2), () => n2.field(o1), () => n2.field(o2), () => n1.later()(o1), () => n1.later()(o2), () => n2.reader(o2), () => n2.reader(o1)]) {
  try { console.log(f()); } catch (e: any) { console.log(e.constructor.name); }
}
