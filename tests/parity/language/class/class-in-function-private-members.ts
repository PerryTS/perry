// Private members of a class declared inside a function: each evaluation has
// its own names, also after the same access has run many times.
const log = (label: string, f: () => unknown) => {
  let out: string;
  try { out = String(f()); } catch (e) { out = (e as Error).constructor.name; }
  console.log(label, out);
};
const warm = (f: () => unknown) => { for (let i = 0; i < 50; i++) f(); };

function make(tag: string) {
  class P {
    #v = 1;
    #late: any;
    static #s = `${tag}s`;
    static made = 0;
    name: string;
    constructor(name: string) { this.name = name; P.made++; }
    #m(x: number) { return `${tag}#m${x}:${this.name}`; }
    get #a() { return `${tag}#a${this.#v}`; }
    set #a(v: any) { this.#v = v; }
    *#g() { yield this.#v; yield this.#v + 1; }
    static #sm(p: P) { return `${tag}#sm${p.#v}`; }
    get(o: P) { return o.#v; }
    set(o: P, v: number) { return (o.#v = v); }
    bump(o: P) { o.#v++; o.#v += 2; return o.#v; }
    call(o: P) { return o.#m(o.#v); }
    acc(o: P) { return o.#a; }
    put(o: P, v: number) { o.#a = v; return o.#v; }
    has(o: any) { return `${#v in o}${#m in o}${#a in o}`; }
    gen(o: P) { return [...o.#g()].join(); }
    arrow(o: P) { return [1, 2].map((x) => o.#v + x).join(); }
    async later(o: P) { await null; return o.#v; }
    keep(o: P, v: any) { o.#late = v; return o.#late; }
    method(o: P) { return o.#m; }
    opt(o: any) { return o?.#v; }
    static stat(c: any) { return c.#s; }
    static smethod(p: P) { return P.#sm(p); }
  }
  return P as any;
}
const P1 = make("1"), P2 = make("2"), P3 = make("3");
const a = new P1("a"), b = new P2("b"), c = new P3("c"), a2 = new P1("a2");
const each = (label: string, f: (self: any, o: any) => unknown) => {
  for (const [k, p] of [["a", a], ["b", b], ["c", c]] as const) {
    warm(() => f(p, p));
    log(`${label} ${k}`, () => f(p, p));
  }
  log(`${label} same evaluation`, () => f(a, a2));
  log(`${label} other evaluation`, () => f(a, b));
  log(`${label} other evaluation back`, () => f(b, a));
  log(`${label} plain object`, () => f(a, { v: 1 }));
  log(`${label} primitive`, () => f(a, 5));
  log(`${label} proxy`, () => f(a, new Proxy(a, {})));
  log(`${label} prototype`, () => f(a, Object.create(a)));
  log(`${label} class`, () => f(a, P1));
  log(`${label} after`, () => f(a, a));
};
each("get", (s, o) => s.get(o));
each("set", (s, o) => s.set(o, 5));
each("bump", (s, o) => s.bump(o));
each("call", (s, o) => s.call(o));
each("accessor", (s, o) => s.acc(o));
each("put", (s, o) => s.put(o, 3));
each("in", (s, o) => s.has(o));
each("generator", (s, o) => s.gen(o));
each("arrow", (s, o) => s.arrow(o));
each("keep", (s, o) => s.keep(o, "kept"));
each("static method", (s, o) => s.constructor.smethod(o));
log("optional", () => `${a.opt(undefined)} ${a.opt(null)} ${a.opt(a)}`);
for (const [k, P] of [["1", P1], ["2", P2]] as const) { warm(() => P.stat(P)); log(`static ${k}`, () => P.stat(P)); }
log("static other", () => P1.stat(P2));
log("static subclass", () => P1.stat(class extends P1 {}));

// The class of the running method decides, not `this`.
const get1 = P1.prototype.get, get2 = P2.prototype.get;
warm(() => get1.call(b, a) + get2.call(a, b));
log("borrowed", () => `${get1.call(b, a)} ${get2.call(a, b)} ${get1.call({}, a)}`);
log("borrowed wrong", () => get1.call(b, b));
log("borrowed wrong again", () => get2.call({}, a));
const m1 = a.method(a);
log("extracted", () => typeof m1);
log("same method", () => a.method(a2) === m1);
log("other method", () => b.method(b) === m1);

// A changed prototype does not move private elements.
Object.setPrototypeOf(a2, P2.prototype);
log("moved get", () => get1.call(a, a2));
log("moved own method", () => a2.get(a2));
log("moved in", () => P1.prototype.has.call(a, a2));

// Fields put on an object by a returning base constructor.
function stamper(tag: string) {
  return class extends (function (o: any) { return o; } as any) {
    #x = tag;
    static read(o: any) { return o.#x; }
    static has(o: any) { return #x in o; }
  } as any;
}
const S1 = stamper("s1"), S2 = stamper("s2"), shared: any = { k: 1 };
new S1(shared);
warm(() => S1.read(shared));
log("stamped", () => `${S1.read(shared)} ${S1.has(shared)} ${S2.has(shared)}`);
log("stamped other", () => S2.read(shared));
new S2(shared);
log("stamped both", () => `${S1.read(shared)} ${S2.read(shared)}`);
log("stamped twice", () => new S1(shared));
const frozen = Object.freeze(new P1("f"));
log("frozen", () => `${a.set(frozen, 9)} ${a.get(frozen)}`);

// A mixin applied several times gives one object several private names.
const counted = (Base: any) => class extends Base {
  #n = 0;
  hit(): number { this.#n += 1; return (super.hit ? super.hit() : 0) + this.#n; }
  static peek(o: any) { return #n in o ? o.#n : "none"; }
};
const M1 = counted(Object) as any, M2 = counted(M1) as any;
const top = new M2(), low = new M1();
warm(() => top.hit());
low.hit();
log("mixins", () => `${top.hit()} ${low.hit()}`);
log("mixin peek", () => [M1, M2].map((M) => `${M.peek(top)}/${M.peek(low)}`).join());

const stepped = (Base: any) => class extends Base {
  #n = 0;
  #step() { return ++this.#n; }
  get #twice() { return this.#n * 2; }
  hit(): string { return `${super.hit ? super.hit() : ""}${this.#step()}/${this.#twice} `; }
};
const T2 = stepped(stepped(Object)) as any, stepper = new T2();
warm(() => stepper.hit());
log("mixin methods", () => stepper.hit());

function inner() {
  class Out {
    #o = "out";
    nest() {
      class In { #i = "in"; both(o: Out) { return `${o.#o}${this.#i}`; } }
      return new In();
    }
  }
  return Out as any;
}
const O1 = inner(), o1 = new O1(), n1 = o1.nest();
warm(() => n1.both(o1));
log("nested", () => n1.both(o1));
(async () => {
  for (let i = 0; i < 20; i++) await a.later(a);
  console.log("async", await a.later(a), await b.later(b));
  await a.later(b).catch((e: Error) => console.log("async other", e.constructor.name));
})();
