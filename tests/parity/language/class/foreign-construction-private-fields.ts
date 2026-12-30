// Reflect.construct with another newTarget: `instanceof`, `#x in o`, reads and
// writes of private fields.
class M {
  #p: any = new Map([["k", 1]]);
  #q: any = 1;
  static has(o: any) { return `${#p in o} ${#q in o}`; }
  static read(o: any) { return o.#p.get("k"); }
  static write(o: any) { o.#q = 5; return o.#q; }
}
class None {}
class One { a = 1; }
class Two { a = 1; b = 2; }
function Old(this: any) { this.a = 1; }
const attempt = (run: () => any) => {
  try {
    return String(run());
  } catch (e: any) {
    return e.constructor.name;
  }
};
const show = (name: string, o: any) =>
  console.log(name, o instanceof M, attempt(() => M.has(o)), attempt(() => M.read(o)), attempt(() => M.write(o)));

for (const V of [None, One, Two, Old] as any[]) {
  const changed: any = new M();
  Object.assign(changed, new V());
  delete changed.a;
  changed.z = 1;
  show("changed instance", changed);
  const foreign: any = Reflect.construct(V, [], M);
  delete foreign.a;
  foreign.z = 1;
  show(`changed ${V.name}`, foreign);
  show(V.name, Reflect.construct(V, [], M));
  const real: any = new M();
  Object.assign(real, new V());
  show("instance", real);
}
show("prototype only", Object.create(M.prototype));
