// A static method that uses `arguments`, alone or beside a rest parameter,
// called through its private name, a computed key, a subclass and a value.
class C {
  static #rest(...c: any[]) { return arguments.length + ":" + c.join(); }
  static #one(a: any, ...c: any[]) { return [arguments.length, a, c.length, arguments[1]].join(); }
  static #args(a?: any) { return Array.from(arguments).join("+") + "|" + a; }
  static #only(...c: any[]) { return c.join("+"); }
  static #dflt(a: any, b = a + 1, ...c: any[]) { return [arguments.length, a, b, c.join("+")].join(); }
  static #kind(...c: any[]) { return Object.prototype.toString.call(arguments) + Array.isArray(arguments) + Array.isArray(c) + [...arguments].length; }
  static #big(...c: any[]) { const kept: any[] = []; for (let i = 0; i < 2000; i++) kept.push({ i, s: "x" + i }); return arguments.length + c.map((v) => v.n).join() + arguments[1].n + kept.length; }
  static async #later(...c: any[]) { const n = arguments.length; await null; return n + ":" + c.join(); }
  static rest(...c: any[]) { return arguments.length + ":" + c.join(); }
  static args(a?: any) { return Array.from(arguments).join("+") + "|" + a; }
  static run() {
    const a = C as any;
    return [C.#rest(1, 2), C.#rest(), C.#one(1, 2, 3), C.#one(1), C.#args(1), (C.#args as any)(1, 2, 3), C.#args(),
      C.#only(1, 2), C.#dflt(1), C.#dflt(1, 5, 6, 7), C.#kind(1, 2), C.#big({ n: 1 }, { n: 2 }), C.#rest(...[1, 2, 3]), C.#args(...([4, 5] as [any])),
      a.rest(1, 2), a["rest"](1, 2, 3), a["args"](1, 2), a.args()];
  }
  static values() { const f = C.#rest, g = C.#args as any; return [f(1, 2), g(1, 2), f.call(null, 3), f.apply(null, [4, 5]), [7].map(C.#rest as any).join()]; }
  static later() { return C.#later(1, 2); }
  static self() { return this.#rest(8, 9); }
}
class D extends C {}
for (const v of C.run()) console.log(v);
console.log(C.values().join(" "));
console.log((D as any).rest(1, 2), (D as any)["args"](3), C.self());
C.later().then((v) => console.log("async", v));
const Expr = class { static both(a: any, ...c: any[]) { return [arguments.length, a, c.join("+")].join(); } static one() { return arguments.length; } };
console.log(Expr.both(1, 2, 3), Expr.both(1), (Expr as any)["both"](4, 5), (Expr as any).both(), (Expr as any).one(1, 2));
