// Every way to call a member of one class evaluation, with the running evaluation read by captured
// variables, private names and super, on the member's own instance and on one of another evaluation.
const show = (name: string, f: () => any) => {
  let out: string;
  try { out = String(f()); } catch (e: any) { out = e.constructor.name; }
  console.log(name, out);
};
class Root { root() { return "root"; } }
function make(tag: string, Parent: any = Root) {
  class A extends Parent {
    other: any; seen: string;
    #p = tag;
    constructor(other?: any) { super(); this.seen = tag + this.#p + (other ? other.name() + other.secret() : ""); }
    #hidden() { return tag + this.#p; }
    get #half() { return "h" + tag; }
    name() { return tag; }
    secret() { return this.#p; }
    get got() { return tag; }
    root() { return tag + super.root(); }
    // each member below uses its own evaluation, calls a member of `other`, then uses its own again
    caps() { return tag + this.other.name() + tag; }
    privs() { return tag + this.other.secret() + this.#q(); }
    #q() { return "q" + tag; }
    supers() { return super.root() + this.other.root() + super.root(); }
    dynamic(k: string) { return tag + this.other[k]() + tag; }
    self() { return tag + this.name() + this.secret() + this.#hidden() + this.#half; }
    get gcaps() { return tag + this.other.name() + this.other.got + tag; }
    get gprivs() { return this.#p + this.other.secret() + this.#hidden(); }
    get gself() { return tag + this.name() + this.secret() + this.got; }
    set put(v: any) { this.#p = tag + v; this.other.take(v); }
    take(v: any) { this.#p = "t" + tag + v; }
    make() { return new (this.constructor as any)(this.other).seen + tag; }
    each() { return [1, 2].map((n) => n + tag + this.other.name() + this.#p).join(); }
    has(o: any) { return #p in o; }
    steal(o: any) { return o.#p; }
    static stat(o: any) { return tag + o.name() + o.secret() + o.#p; }
    get [Symbol.toStringTag]() { return tag + this.other.secret(); }
    toString() { return tag + this.other.name() + this.#p; }
    *[Symbol.iterator]() { yield tag + this.other.name(); yield this.#p + this.other.secret(); }
    async wait() { const a = tag + this.other.secret(); await null; return a + this.#p + this.other.name(); }
  }
  return A as any;
}
const A = make("a"), B = make("b"), C = make("c"), D = make("d", A);
class S extends (B as any) { extra() { return super.self() + super.caps(); } }
const a = new A(), b = new B(), c = new C(), d = new D(), s: any = new S();
const all: any = { a, b, c, d, s };
a.other = b; b.other = c; c.other = a; d.other = s; s.other = d;
const methods = ["caps", "privs", "supers", "self", "make", "each", "toString", "root"];
const getters = ["gcaps", "gprivs", "gself", "got"];
for (const [n, o] of Object.entries<any>(all)) {
  show(n + " direct", () => [o.caps(), o.privs(), o.supers(), o.self(), o.make(), o.each(), o.toString(), o.gcaps, o.gprivs, o.gself].join());
  for (const k of methods) {
    show(`${n} [${k}]`, () => o[k]());
    show(`${n} ${k} call`, () => [o[k].call(o), o[k].apply(o, []), o[k].bind(o)(), Reflect.apply(o[k], o, [])].join());
    show(`${n} ${k} callback`, () => [[0].map(o[k], o), [o].map((x) => x[k]())].join());
    show(`${n} ${k} proxy`, () => (k === "caps" || k === "root" ? new Proxy(o, {})[k]() : "-"));
  }
  for (const k of getters) show(`${n} get ${k}`, () => [o[k], Reflect.get(o, k), Object.getOwnPropertyDescriptor(o.constructor === S ? B.prototype : o.constructor.prototype, k)!.get!.call(o)].join());
  show(n + " runtime", () => [`${o}`, Object.prototype.toString.call(o), [...o].join()].join());
  show(n + " dynamic", () => ["name", "secret", "caps", "self"].map((k) => o.dynamic(k)).join());
}
show("s extra", () => s.extra());
for (const X of [A, B, C, D]) for (const o of [a, b, c, d, s]) {
  const p = X.prototype, id = new X().name() + o.name();
  for (const k of methods) show(`borrow ${id} ${k}`, () => p[k].call(o));
  for (const k of getters) show(`borrow ${id} get ${k}`, () => [Reflect.get(p, k, o), Object.getOwnPropertyDescriptor(p, k)!.get!.call(o)].join());
  show(`borrow ${id} has`, () => [p.has.call(o, o), p.has.call(o, new X()), p.has.call(undefined, a)].join());
  show(`borrow ${id} steal`, () => p.steal.call(o, new X()));
  show(`borrow ${id} foreign`, () => p.steal.call(o, o));
  show(`static ${id}`, () => X.stat(o));
  show(`static ${id} call`, () => X.stat.call(undefined, new X()));
  show(`borrow ${id} iterate`, () => [...p[Symbol.iterator].call(o)].join());
}
for (const [n, o] of Object.entries<any>(all)) {
  show(n + " put", () => { o.put = 1; return o.secret() + o.other.secret(); });
  show(n + " [put]", () => { o["put"] = 2; Reflect.set(o, "put", 3); return o.secret() + o.other.secret(); });
}
Promise.all([a, b, c, d, s].flatMap((o) => [o.wait(), o["wait"](), o.wait.call(o)])).then((r) => console.log(r.join()));
