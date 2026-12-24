// A call of a private static field reads the field's value and calls it with
// the receiver as `this`.
let n: any = 0;
function self(): any { n++; return A; }
class A {
  static #q: any = function (this: any, ...a: any[]): any { return (this === A) + ":" + a.join(); };
  static #bad: any = 5;
  static all(o: any): any {
    return [o.#q(1), o.#q(1, ...[2, 3]), o?.#q(4), o.#q?.(5), self().#q(6), self().#q(...[7]), n].join(" ");
  }
  static foreign(o: any): any { try { return o.#q(1); } catch (e: any) { return e.name; } }
  static bad(): any { try { return this.#bad(); } catch (e: any) { return e.name; } }
  static set(): any { this.#q = () => "new"; return this.#q(); }
}
console.log((A as any).all(A));
console.log((A as any).foreign({}), (A as any).bad(), (A as any).set());

function make(t: any): any {
  return class {
    static #v: any = () => t;
    static #n: any = t;
    static get(): any { return this.#v() + this.#n; }
    static put(x: any): any { this.#n = x; }
  };
}
const a: any = make("a"), b: any = make("b");
a.put("z");
console.log(a.get(), b.get());
export {};
