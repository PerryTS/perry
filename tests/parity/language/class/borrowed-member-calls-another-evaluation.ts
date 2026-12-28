// A member of one evaluation calls ordinary members of an instance of another evaluation.
function make(tag: string) {
  class A {
    other: any;
    #p = tag;
    name() { return tag; }
    secret() { return this.#p; }
    get pair() { return tag + this.other.name(); }
    get secrets() { return this.#p + this.other.secret(); }
    both() { return tag + this.other.name(); }
    run(f: any) { return tag + f(); }
  }
  return A as any;
}
const A = make("a"), B = make("b"), C = make("c");
const a = new A(), b = new B(), c = new C();
a.other = b; b.other = c; c.other = a;
const pair = Object.getOwnPropertyDescriptor(A.prototype, "pair")!.get!;
console.log("own", b.name(), c.name(), b.pair, b.both());
for (const o of [a, b, c]) for (const k of ["pair", "secrets"]) console.log(k, o[k], Reflect.get(o, k));
console.log("borrowed getter", pair.call(b), Reflect.get(A.prototype, "pair", b));
console.log("borrowed method", A.prototype.both.call(b));
console.log("borrowed callback", A.prototype.run.call(b, () => c.name()));
