// A private member called at the end of an optional chain keeps its receiver and brand check.
const log: string[] = [];
const T = (n: string, f: () => any) => { try { console.log(n, f(), log.join()); } catch (e: any) { console.log(n, e.constructor.name, log.join()); } log.length = 0; };
const arg = (v: number) => (log.push("arg"), v);
class A {
  v = "A"; #f: any = function (this: any, x: number) { return this.v + "f" + x; };
  get #g(): any { log.push("get"); return this.#f; }
  #m(x: number) { return this.v + x; }
  static #s(x: number) { return "s" + x; }
  #self = this;
  static run(n: string, b: any) {
    T(n + " m", () => b?.a.#m(arg(3))); T(n + " f", () => b?.a.#f(arg(3))); T(n + " g", () => b?.a.#g(arg(3)));
    T(n + " m?", () => b?.a.#m?.(arg(3))); T(n + " f?", () => b?.a.#f?.(arg(3))); T(n + " g?", () => b?.a.#g?.(arg(3)));
    T(n + " direct", () => b?.a?.#m(arg(3))); T(n + " deep", () => b?.a.#self.#m(arg(3))); T(n + " more", () => b?.a.#m(arg(3)).length);
    T(n + " spread", () => b?.a.#m(...[arg(3)])); T(n + " call", () => b?.get().#m(arg(3))); T(n + " static", () => b?.k.#s(arg(3))); T(n + " paren", () => (b?.a).#m(arg(3)));
    T(n + " read", () => b?.a.#f === b?.a.#g);
  }
}
A.run("obj", { a: new A(), k: A, get() { log.push("recv"); return this.a; } }); A.run("null", null); A.run("other", { a: {}, k: {}, get() { return {}; } });
