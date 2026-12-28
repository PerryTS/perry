// `new (class {...})()` evaluates the class each time it runs.
const make = (tag: number) =>
  new (class {
    #secret = tag;
    static count = 0;
    read(o: any) { return #secret in o ? o.#secret : "other class"; }
    bump() { return ++(this.constructor as any).count; }
  })();
const a = make(1);
const b = make(2);
console.log(a.constructor === b.constructor, Object.getPrototypeOf(a) === Object.getPrototypeOf(b));
console.log(a.read(a), a.read(b), b.read(b));
console.log(a.bump(), a.bump(), b.bump());
const seen = new Set<unknown>();
for (let i = 0; i < 3; i++) seen.add(new (class Named { v = i; })().constructor);
console.log(seen.size, [...seen].map((c: any) => c.name).join());
