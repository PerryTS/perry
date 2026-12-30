// Keys added by `o.k = v` in functions and methods: the order of the keys and
// everything that can stop, redirect or reorder an add. Each case runs its
// stores more than once, so one store meets both a new object and a changed one.
"use strict";
const show = (label: string, v: unknown) => console.log(label, v);
const attempt = (f: () => unknown) => {
  try {
    return f();
  } catch (e) {
    return (e as Error).constructor.name;
  }
};
const describe = (o: any) =>
  Object.keys(o).map((k) => {
    const d = Object.getOwnPropertyDescriptor(o, k)!;
    return `${k}:${"value" in d ? String(d.value) : "accessor"}:${+!!d.writable}${+!!d.enumerable}${+!!d.configurable}`;
  });

function fill(o: any, n: number) {
  o.alpha = n;
  o.beta = `b${n}`;
  o.gamma = { n };
  o.delta = undefined;
  return o;
}
class Base {
  first = "f";
  init(n: number): any {
    const self: any = this;
    self.alpha = n;
    self.beta = `b${n}`;
    self.gamma = [n];
    return self;
  }
}
class Derived extends Base {
  second = "s";
  init(n: number): any {
    super.init(n);
    (this as any).omega = n + 1;
    return this;
  }
}

for (let i = 0; i < 3; i++) {
  show("fresh", describe(fill({}, i)));
  show("base", describe(new Base().init(i)));
  show("derived", describe(new Derived().init(i)));
}

// Some keys are already there, or come first.
for (const start of [{ beta: 0 }, { delta: 0, alpha: 0 }, { zeta: 0 }, { gamma: 0, 7: 0, 2: 0 }]) {
  show("partial", Object.keys(fill({ ...start }, 1)));
}
function backwards(o: any) {
  o.delta = 4;
  o.gamma = 3;
  o.beta = 2;
  o.alpha = 1;
  return o;
}
show("backwards", Object.keys(backwards({})));
show("backwards base", Object.keys(backwards(new Base())));
show("backwards then again", Object.keys(fill(backwards(new Base()), 1)));
function some(flags: number) {
  const o: any = {};
  if (flags & 4) o.c = "c";
  if (flags & 1) o.a = "a";
  if (flags & 2) o.b = "b";
  if (flags & 1) o.c = "C";
  o[Symbol.for("s")] = 1;
  if (flags & 8) o.a = "A";
  return o;
}
for (let f = 0; f < 16; f++) show(`some ${f}`, JSON.stringify(some(f)));

// Deleted keys go to the end when they come back.
for (let i = 0; i < 2; i++) {
  const o = fill({}, i);
  delete o.beta;
  show("deleted", ["beta" in o, Object.keys(o)]);
  show("added again", Object.keys(fill(o, i)));
  const d = new Base().init(i);
  delete d.alpha;
  delete d.first;
  show("instance again", Object.keys(d.init(i)));
}

// Objects that take no new keys, or no writes.
for (const lock of [Object.freeze, Object.seal, Object.preventExtensions] as any[]) {
  for (const make of [() => ({}), () => ({ alpha: 0 }), () => new Base()] as any[]) {
    const o = lock(make());
    show("locked", [attempt(() => fill(o, 5)), describe(o)]);
  }
  const b = lock(new Base()) as any;
  show("locked init", [attempt(() => b.init(5)), describe(b)]);
}
const halfway: any = new Base();
halfway.alpha = 1;
Object.preventExtensions(halfway);
show("locked halfway", [attempt(() => halfway.init(9)), describe(halfway)]);

// Own keys with attributes.
const fixed: any = {};
Object.defineProperty(fixed, "beta", { value: "fixed", enumerable: true });
show("own read-only", [attempt(() => fill(fixed, 1)), describe(fixed)]);
const hidden: any = new Base();
Object.defineProperty(hidden, "beta", { value: 0, writable: true });
hidden.init(4);
show("own hidden", [hidden.beta, Object.keys(hidden)]);
const own: any = {};
let taken: unknown[] = [];
Object.defineProperty(own, "gamma", { set: (v) => taken.push(v), enumerable: true });
fill(own, 6);
show("own setter", [taken, describe(own)]);

// Prototypes: a setter, a getter alone, a read-only value, a plain value.
const protos: Record<string, any> = {
  setter: { set beta(v: unknown) { taken.push([this === current, v]); } },
  getter: { get beta() { return "got"; } },
  readonly: Object.defineProperty({}, "beta", { value: "ro" }),
  plain: { beta: "inherited" },
  deep: Object.create({ set gamma(v: unknown) { taken.push(v); } }),
  none: null,
};
let current: any;
for (const name in protos) {
  for (const make of [() => Object.create(protos[name]), () => Object.setPrototypeOf({}, protos[name]), () => Object.setPrototypeOf(new Base(), protos[name])]) {
    taken = [];
    current = make();
    show(name, [attempt(() => fill(current, 2) && 1), JSON.stringify(taken), describe(current)]);
  }
}
class Reader extends Base {
  get beta() { return "class"; }
}
show("class getter", [attempt(() => new Reader().init(1))]);
class Writer extends Base {
  seen: unknown[] = [];
  set gamma(v: unknown) { this.seen.push(v); }
}
const w = new Writer().init(3);
show("class setter", [JSON.stringify(w.seen), Object.keys(w)]);

// The chain changes after the stores have run.
const add = (o: any) => { o.late = 1; o.later = 2; return o; };
class Plain {}
show("before", [Object.keys(add({})), Object.keys(add(new Plain()))]);
Object.defineProperty(Plain.prototype, "late", { set(v) { taken.push(v); }, configurable: true });
taken = [];
show("class changed", [Object.keys(add(new Plain())), taken.length, Object.keys(add({}))]);
delete (Plain.prototype as any).late;
show("class restored", Object.keys(add(new Plain())));
Object.freeze(Plain.prototype);
show("class frozen", Object.keys(add(new Plain())));

// An object that others inherit from, and one whose key is `__proto__`.
const parent: any = {};
const child = Object.create(parent);
fill(parent, 8);
show("parent", [child.alpha, child.beta, Object.keys(child), Object.keys(parent)]);
const reparent = (o: any, p: any) => { o.alpha = 1; o.__proto__ = p; o.beta = 2; return o; };
for (const p of [parent, null, 5]) show("__proto__", [Object.keys(reparent({}, p)), Object.getPrototypeOf(reparent({}, p)) === p]);

// A proxy sees every add; a proxy on the chain too.
const log: string[] = [];
const spy = (t: any) => new Proxy(t, {
  set(o, k, v, r) { log.push(`set ${String(k)}`); return Reflect.set(o, k, v, r); },
  defineProperty(o, k, d) { log.push(`define ${String(k)}`); return Reflect.defineProperty(o, k, d); },
});
show("proxy", Object.keys(fill(spy({}), 1)));
show("behind proxy", Object.keys(fill(Object.create(spy({})), 1)));
show("proxy log", log.join());

// Loops over names, integer names, and many keys.
const names = ["alpha", "beta", "10", "gamma", "2", "delta", "alpha"];
for (let i = 0; i < 2; i++) {
  const o: any = {}, b: any = new Base();
  for (const k of names) o[k] = b[k] = k + i;
  show("loop", [Object.keys(o).join(), Object.values(b).join()]);
}
const many: any = fill({}, 0);
for (let i = 0; i < 300; i++) many[`k${i}`] = i;
fill(many, 1);
show("many", [Object.keys(many).length, Object.keys(many).slice(0, 6).join(), many.k299, many.alpha]);

// Values that only the new keys keep alive.
const kept: any[] = [];
for (let i = 0; i < 20000; i++) {
  const o = i & 1 ? fill({}, i) : new Base().init(i);
  if (i % 100 < 2) kept.push(o);
}
show("kept", kept.every((o) => o.beta === `b${o.alpha}` && (o.gamma.n ?? o.gamma[0]) === o.alpha));
