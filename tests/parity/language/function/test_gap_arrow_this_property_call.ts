// An arrow that reads `this` keeps the `this` of the place it was written,
// whoever calls it and however the call is made. A method, an accessor or a
// `function` takes the receiver of the call, also right next to such an arrow.
function log(label: string, ...v: any[]) {
  console.log(label + ": " + v.map((x) => String(x)).join(" "));
}
const key = (s: string) => s.split("").join("");

// --- arrow class fields
class A {
  tag: string;
  h = (i: number) => this.tag + i;
  none = () => this.tag;
  rest = (...xs: number[]) => this.tag + xs.join("+");
  def = (a = 5) => this.tag + a;
  nest = () => () => (x: number) => this.tag + x;
  set = (v: string) => {
    this.tag = v;
    return this;
  };
  constructor(tag: string) {
    this.tag = tag;
  }
  own(i: number) {
    return this.h(i);
  }
}
class B extends A {
  h2 = (i: number) => "b" + this.h(i);
  viaSuper = () => super.own(8);
}
const a: any = new A("a");
const b: any = new B("bb");
log("plain", a.h(1), b.h(2), b.h2(3), b.viaSuper(), a.own(4), a.none(), a.def(), a.def(6));
let sum = "";
for (let i = 0; i < 6; i++) sum += (i & 1 ? a : b).h(i);
log("loop", sum);
log("extra and missing", a.h(1, 2, 3), a.h());
log("nested", a.nest()()(7));

// --- the same function as a field of another object
const other: any = { tag: "other", h: a.h, nest: a.nest };
class Holder {
  tag = "holder";
  h: any;
  constructor(f: any) {
    this.h = f;
  }
}
const holder: any = new Holder(a.h);
const derived: any = Object.create(a, { tag: { value: "derived" } });
log("borrowed", other.h(1), holder.h(2), derived.h(3), other.nest()()(4));
log("same function", other.h === a.h, holder.h === a.h);
log("in an array", [a.h][0](5), [a.h].map((f) => f(6))[0]);

// --- call, apply, bind, Reflect.apply
log("call", a.h.call(other, 1), a.h.call(undefined, 2), a.h.call(null), a.h.call(7, 3));
log("apply", a.h.apply(other, [1]), a.h.apply(other, [2, 3]), a.rest.apply(other, [4, 5]));
log("bind", a.h.bind(other)(1), a.h.bind(other, 2)(), a.h.bind(other).call(holder, 3));
const boundHolder: any = { tag: "x", f: a.h.bind(other) };
log("bound as a field", boundHolder.f(4));
log("Reflect.apply", Reflect.apply(a.h, other, [9]));
log("nested call", a.nest.call(other).call(other).call(other, 1));

// --- computed key, spread, optional call
log("computed", a[key("h")](1), other[key("h")](2), a[key("missing")]?.(1));
log("spread", a.h(...[1, 2]), a.rest(...[1, 2], 3), other.h(...[4]), a[key("rest")](...[5, 6]));
log("optional", a.h?.(1), a.nothing?.(1), a?.h(2));

// --- the stored `this` is live, not a copy
a.set("A2");
log("after write", a.h(1), other.h(2), other.nest()()(3));
log("returns its own this", a.set.call(other, "A3") === a, other.tag);

// --- replaced, deleted and shadowed fields
const c: any = new A("c");
c.h = function (this: any, i: number) {
  return "fn" + this.tag + i;
};
log("replaced", c.h(1), c.h.call(other, 2));
c.h = a.h;
log("replaced back", c.h(1));
delete c.h;
try {
  c.h(1);
  log("deleted", "no error");
} catch (e) {
  log("deleted", e instanceof TypeError);
}

// --- getter, setter, proxy trap, toString/valueOf/toJSON/iterator
class Maker {
  tag = "maker";
  seen = "";
  accessor() {
    const o: any = { tag: "target" };
    Object.defineProperty(o, "p", {
      get: () => this.tag,
      set: (v) => {
        this.seen = v;
      },
    });
    return o;
  }
  proxy() {
    return new Proxy<any>({ tag: "target" }, {
      get: (_t, k) => this.tag + String(k),
      has: () => this.tag === "maker",
    });
  }
  literal(more: any) {
    return {
      tag: "lit",
      f: (i: number) => this.tag + i,
      m(i: number) {
        return (this as any).tag + i;
      },
      g: function (this: any, i: number) {
        return this.tag + i;
      },
      inner() {
        return () => (this as any).tag;
      },
      get acc() {
        return (this as any).tag;
      },
      [key("comp")]: (i: number) => this.tag + i,
      ...more,
    };
  }
  small() {
    return { tag: "small", f: () => this.tag };
  }
  twoLevels() {
    return { tag: "outer", o: { tag: "inner", f: () => this.tag, m() { return (this as any).tag; } } };
  }
  withProto() {
    return { __proto__: { tag: "proto", p: () => this.tag }, f: () => this.tag } as any;
  }
  conversions() {
    return { toString: () => this.tag, valueOf: () => this.tag.length, toJSON: () => this.tag };
  }
  callbacks() {
    return [3, 1, 2].sort((x, y) => (this.tag ? x - y : 0)).map((x) => this.tag + x).join();
  }
  iter() {
    let n = 0;
    return { [Symbol.iterator]: () => ({ next: () => ({ done: n >= 2, value: this.tag + n++ }) }) };
  }
}
const mk = new Maker();
const acc = mk.accessor();
acc.p = "stored";
log("accessor", acc.p, mk.seen);
const px = mk.proxy();
log("proxy", px.foo, "bar" in px);
const lit: any = mk.literal({ extra: () => "extra" });
log("literal", lit.f(1), lit.m(2), lit.g(3), lit.inner()(), lit.acc, lit.comp(4), lit.extra());
log("literal small", mk.small().f(), mk.twoLevels().o.f(), mk.twoLevels().o.m());
const wp = mk.withProto();
log("literal proto", wp.f(), wp.p(), wp.tag);
const conv: any = mk.conversions();
log("conversions", `${conv}`, +conv, JSON.stringify(conv));
log("callbacks", mk.callbacks(), [...(mk.iter() as any)].join());

// --- methods borrowed by another object take the new receiver
const thief: any = { tag: "thief", m: lit.m, g: lit.g, inner: lit.inner, f: lit.f };
log("borrowed methods", thief.m(1), thief.g(2), thief.inner()(), thief.f(3));
log("methods by call", lit.m.call(other, 1), lit.g.apply(thief, [2]), lit.inner.call(other)());
Object.defineProperty(thief, "acc", Object.getOwnPropertyDescriptor(lit, "acc") ?? {});
log("same arrow elsewhere", [thief.f === lit.f, lit.f.call(thief, 9)].join());
const desc = { get() { return (this as any).tag; }, tag: "descriptor" };
const onto: any = Object.defineProperty({ tag: "onto" }, "q", desc);
log("descriptor getter", onto.q);

// --- static fields and static blocks
class S {
  static tag = "S";
  static f = (i: number) => this.tag + i;
  static g: any;
  static {
    this.g = (i: number) => this.tag + "g" + i;
  }
}
class T extends S {
  static override tag = "T";
}
log("static", S.f(1), T.f(2), S.g(3), T.g(4), (S as any)[key("f")](5), S.f.call(T, 6));

// --- private names
class P {
  #x = 4;
  #f = (i: number) => this.#x + i;
  pub = (i: number) => this.#f(i);
}
const p: any = new P();
log("private", p.pub(1), { pub: p.pub }.pub(2), p.pub.call({}, 3));

// --- new.target next to this
function Ctor(this: any) {
  this.tag = "ctor";
  this.f = () => this.tag + " " + (new.target === Ctor);
  const o = { tag: "wrong", f: () => this.tag + " " + (new.target === Ctor) };
  this.o = o;
}
const made: any = new (Ctor as any)();
log("new.target", made.f(), made.o.f(), made.f.call(other));

// --- not a constructor, no prototype
try {
  new a.h(1);
  log("new arrow", "no error");
} catch (e) {
  log("new arrow", e instanceof TypeError);
}
log("shape", "prototype" in a.h, a.h.length, a.h.name);

// --- generators and async bodies
class G {
  tag = "g";
  *gen(n: number): any {
    const f = (i: number) => this.tag + i;
    const o: any = { tag: "no", f };
    for (let i = 0; i < n; i++) yield o.f(i) + f.call(o, i);
    yield* [1, 2].map((x) => this.tag + x);
    yield { tag: "no", late: () => this.tag };
  }
  async as(v: any) {
    const before = { tag: "no", f: () => this.tag };
    const w = await v;
    const after = { tag: "no", f: () => this.tag + w };
    return before.f() + after.f() + after.f.call({ tag: "no" });
  }
  field = async (v: any) => {
    const w = await v;
    return this.tag + w + [1].map((x) => this.tag + x)[0];
  };
  async *ag() {
    const f = () => this.tag;
    yield { tag: "no", f }.f();
    await null;
    yield { tag: "no", f }.f() + "2";
  }
}
const g: any = new G();
const items = [...g.gen(2)];
log("generator", items.slice(0, 4).join(), items[4].late(), items[4].late.call(other));
const stolenGen: any = { tag: "sg", gen: g.gen };
log("borrowed generator", [...stolenGen.gen(1)].slice(0, 2).join());

async function main() {
  log("async", await g.as("1"), await g.as.call({ tag: "recv" }, "2"));
  const elsewhere = { tag: "no", field: g.field };
  log("async field", await g.field("3"), await elsewhere.field("4"), await g.field.call(other, "5"));
  const out: string[] = [];
  for await (const v of g.ag()) out.push(v);
  log("async generator", out.join());
  // Objects that die while their arrows live, and arrows that die young.
  const kept: any[] = [];
  for (let i = 0; i < 20000; i++) {
    const o: any = { n: i, h: new A("k" + i).h };
    if (i % 4000 === 0) kept.push(o);
  }
  log("kept", kept.map((o) => o.h(o.n)).join());
}
main();
