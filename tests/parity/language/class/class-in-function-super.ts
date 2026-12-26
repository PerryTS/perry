// `super` in a class declared inside a function: warm each call site, change
// what the lookup depends on, and check that the next call sees the change.
const log = (label: string, f: () => unknown) => {
  let out: string;
  try { out = String(f()); } catch (e) { out = (e as Error).constructor.name; }
  console.log(label, out);
};
const warm = (f: () => unknown) => { for (let i = 0; i < 50; i++) f(); };

function make(tag: string) {
  class A {
    m(x: number): any { return `${tag}A.m${x}`; }
    get g(): any { return `A.g:${(this as any).name}`; }
    static s() { return `${tag}A.s`; }
  }
  class B extends A {
    name = `${tag}b`;
    m(x: number) { return `B>${super.m(x)}`; }
    read() { return (super.m as any) === undefined ? "none" : typeof super.m; }
    getter() { return super.g; }
    arrow(x: number) { return [1, 2].map((y) => super.m(x + y)).join(); }
    *gen(x: number) { yield super.m(x); yield super.m(x + 1); }
    async later(x: number) { await null; return super.m(x); }
    async *both(x: number) { yield super.m(x); await null; yield super.g; }
    extra() { return (super.toString as any) === Object.prototype.toString; }
    missing() { return (super.nothing as any)?.(); }
    static s() { return `B>${super.s()}`; }
  }
  return { A, B } as any;
}

const one = make("1"), two = make("2");
const b1 = new one.B(), b2 = new two.B();
const all = (b: any) => `${b.m(1)} ${b.read()} ${b.getter()} ${b.arrow(1)} ${[...b.gen(1)]} ${b.extra()} ${b.missing()}`;
warm(() => { all(b1); all(b2); one.B.s(); two.B.s(); });
log("first", () => all(b1));
log("second", () => all(b2));
log("static", () => one.B.s() + two.B.s());

log("replaced", () => { one.A.prototype.m = function () { return `new:${this.name}`; }; return all(b1); });
log("other evaluation", () => all(b2));
log("deleted", () => { delete one.A.prototype.m; return b1.read(); });
log("deleted call", () => b1.m(1));
log("added above the parent", () => {
  Object.setPrototypeOf(one.A.prototype, { m: () => "above" });
  return b1.m(1);
});
log("above removed", () => { Object.setPrototypeOf(one.A.prototype, Object.prototype); return b1.read(); });
log("after", () => b1.m(1));
log("accessor", () => {
  let reads = 0;
  Object.defineProperty(one.A.prototype, "m", { get() { reads++; return () => `got${reads}:${this.name}`; }, configurable: true });
  return b1.m(1) + b1.m(1);
});
log("getter only setter", () => {
  Object.defineProperty(one.A.prototype, "g", { set(_v) {}, get: undefined, configurable: true });
  return b1.getter();
});
log("getter to data", () => {
  Object.defineProperty(one.A.prototype, "g", { value: 7, configurable: true, writable: true });
  return b1.getter();
});

const three = make("3"), b3 = new three.B();
warm(() => all(b3));
log("class prototype only", () => { Object.setPrototypeOf(three.B, two.A); return b3.m(1) + three.B.s(); });
log("home prototype", () => { Object.setPrototypeOf(three.B.prototype, two.A.prototype); return all(b3); });
log("parent prototype", () => {
  Object.setPrototypeOf(two.A.prototype, { nothing: () => "found" });
  return b3.missing();
});
log("plain object", () => { Object.setPrototypeOf(three.B.prototype, { m: (x: number) => `plain${x}` }); return all(b3); });
log("null", () => { Object.setPrototypeOf(three.B.prototype, null); return b3.read() + b3.m(1); });
log("proxy", () => {
  const seen: string[] = [];
  Object.setPrototypeOf(three.B.prototype, new Proxy(two.A.prototype, {
    get(t, k, r) { seen.push(`${String(k)}:${r === b3}`); return Reflect.get(t, k, r); },
  }));
  return b3.m(1) + b3.getter() + seen;
});
log("receiver prototype", () => {
  const four = make("4"), b4 = new four.B();
  warm(() => b4.m(1));
  Object.setPrototypeOf(b4, two.B.prototype);
  return four.B.prototype.m.call(b4, 3) + b4.m(3);
});

const five = make("5"), b5 = new five.B();
warm(() => all(b5));
const borrowed = { name: "o", m: five.B.prototype.m, getter: five.B.prototype.getter, gen: five.B.prototype.gen, arrow: five.B.prototype.arrow };
Object.setPrototypeOf(borrowed, { m: () => "wrong", g: "wrong" });
log("borrowed", () => `${borrowed.m(1)} ${borrowed.getter()} ${[...borrowed.gen(1)]} ${borrowed.arrow(2)}`);
log("borrowed primitive", () => five.B.prototype.m.call(5, 1) + five.B.prototype.getter.call("s"));
log("not callable", () => { five.A.prototype.m = 5; return b5.m(1); });

function builtin(Base: any) {
  return class extends Base {
    push(...v: any[]) { return super.push(...v) + 100; }
    get(k: any) { return `<${super.get(k)}>`; }
    toString() { return `[${super.toString()}]`; }
  } as any;
}
log("array", () => { const C = builtin(Array), c = new C(); warm(() => c.push(1)); return c.push(1) + String(c.length); });
log("map", () => { const C = builtin(Map), c = new C([["a", 1]]); warm(() => c.get("a")); return c.get("a"); });
log("error", () => { const C = builtin(Error), c = new C("boom"); warm(() => c.toString()); return c.toString(); });
log("null parent", () => {
  const C = (() => { class N extends (null as any) { static make() { return Object.create(N.prototype); } m() { return super.m; } } return N; })() as any;
  return C.make().m();
});

// An element of an array is in no shape.
log("array as the prototype", () => {
  const C = (() => {
    class P {}
    return class extends P {
      first() { return (super["0" as keyof P] as any); }
      size() { return (super["length" as keyof P] as any); }
    };
  })() as any;
  const c = new C(), before = c.first();
  Object.setPrototypeOf(C.prototype, [7, 8]);
  warm(() => c.first());
  const array = [c.first(), c.size()];
  Object.setPrototypeOf(C.prototype, Object.freeze([9]));
  return [before, ...array, c.first(), c.size()].join(" ");
});
log("array as the prototype of a literal", () => {
  const o: any = { first() { return (super["0" as never] as any); } };
  Object.setPrototypeOf(o, ["a", "b"]);
  return o.first();
});

const counted = (Base: any) => class extends Base { m(x: number) { return super.m(x) + 1; } };
class Root { m(x: number) { return x; } }
const Mixed = counted(counted(counted(Root))) as any, Other = counted(Root) as any;
const mixed = new Mixed(), other = new Other();
warm(() => mixed.m(1) + other.m(1));
log("mixins", () => `${mixed.m(1)} ${other.m(1)}`);
log("mixin root replaced", () => { Root.prototype.m = (x) => x * 10; return `${mixed.m(1)} ${other.m(1)}`; });

(async () => {
  const six = make("6"), b6 = new six.B();
  for (let i = 0; i < 20; i++) await b6.later(i);
  console.log("async", await b6.later(1));
  const pending = b6.later(2);
  six.A.prototype.m = () => "changed while waiting";
  console.log("async changed", await pending);
  for await (const v of b6.both(1)) console.log("async generator", v);
})();
