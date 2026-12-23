// A private static method read as a value is the declared function: a generator
// has its own `prototype`, and each kind has its own [[Prototype]].
const GF: any = Object.getPrototypeOf(function* () {});
const AGF: any = Object.getPrototypeOf(async function* () {});
const AF: any = Object.getPrototypeOf(async function () {});
const kind = (f: any): string => {
  const p = Object.getPrototypeOf(f);
  return p === GF ? "generator" : p === AGF ? "async generator" : p === AF ? "async" : p === Function.prototype ? "function" : "?";
};
class C {
  static *#g(a: any, b: any): any { yield a; yield b; return this === C; }
  static async *#ag(a: any): any { yield a; }
  static #m(a: any, b: any) { return [this === C, a, b].join(); }
  static async #am(a: any) { return a; }
  static #count = 3;
  static *#fields(): any { yield this.#count; yield C.#count; }
  static values(): Record<string, any> { return { g: C.#g, ag: this.#ag, m: C.#m, am: C.#am, fields: C.#fields }; }
  static call(...args: any[]) { return [...(C.#g as any)(...args)]; }
  static direct() { return C.#g(1, 2).next().value; }
  static viaThis() { const it = this.#g("x", 0); it.next(); it.next(); return it.next().value; }
  static async collect() { const out: any[] = []; for await (const v of C.#ag("ag")) out.push(v); return out; }
  static own() { return [...C.#fields()]; }
}
async function main(): Promise<void> {
  const values = C.values();
  for (const key of Object.keys(values)) {
    const f = values[key];
    const own = Object.hasOwn(f, "prototype");
    console.log(key, kind(f), f.name, f.length, own, Object.getOwnPropertyNames(f).join(), Object.prototype.toString.call(f));
    if (own) {
      const base = kind(f) === "generator" ? GF.prototype : AGF.prototype;
      console.log(key, Object.getPrototypeOf(f.prototype) === base, JSON.stringify(Object.getOwnPropertyDescriptor(f, "prototype")), Object.getPrototypeOf(f.call(C)) === f.prototype, f.call(C) instanceof f);
    }
    console.log(key, f === C.values()[key]);
    try {
      new f();
    } catch (error: any) {
      console.log(key, error.name);
    }
  }
  console.log([...values.g(5, 6)], values.m.call(C, 1, 2), values.m.call(undefined, 1, 2), await values.am(7));
  console.log([...values.fields.call(C)], C.own());
  console.log(C.call(3, 4), C.direct(), C.viaThis(), await C.collect());
  values.g.prototype = { tag: "replaced" };
  console.log(values.g().tag, C.values().g.prototype.tag);
  // Each evaluation of a class expression has its own functions.
  const make = (tag: string) => class {
    static #tag = tag;
    static *#g(): any { yield this.#tag; }
    static value() { return this.#g; }
    static run() { return [...this.#g()]; }
  };
  const A = make("a"), B = make("b");
  console.log(A.value() === A.value(), A.value() === B.value(), A.value().prototype === B.value().prototype, kind(B.value()));
  console.log(A.run(), B.run(), [...A.value().call(A)], [...B.value().call(B)]);
  // An extracted function keeps the private names of its own evaluation.
  const brand = () => class {
    #x = 1;
    static #has(o: object) { return #x in o; }
    static value() { return this.#has; }
  };
  const C1 = brand(), C2 = brand();
  for (const D of [C1, C2]) {
    const has = D.value();
    console.log(has(new C1()), has.call(undefined, new C2()), has.call(C1, new C2()));
  }
}
main();
