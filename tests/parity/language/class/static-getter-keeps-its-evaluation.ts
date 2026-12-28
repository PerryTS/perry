// A static getter run on another receiver reads the captures of the evaluation
// that declares it.
function make(label: string): any {
  return class M {
    static tag = "tag-" + label;
    static get who(): string {
      return label + ":" + (this === undefined ? "undefined" : (this as any).tag);
    }
  };
}
const A = make("a"), B = make("b");
class D extends B {}
const viaTrap = (target: any): any =>
  new Proxy(target, { get: (t, k, r) => Reflect.get(t, k, r) });

console.log(viaTrap(A).who, viaTrap(B).who, viaTrap(D).who);
console.log((new Proxy(B, {}) as any).who, (new Proxy(D, {}) as any).who);
console.log(Reflect.get(B, "who", undefined), Reflect.get(D, "who", undefined));
console.log(Reflect.get(B, "who", { tag: "other" }), Reflect.get(D, "who", A));
