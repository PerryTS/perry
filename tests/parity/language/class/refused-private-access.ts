// Every private access here meets an object without the element. Each class
// also has receivers the compiler knows, so its accesses may be compiled
// without a check.
const attempt = (label: string, f: () => unknown) => {
  try {
    console.log(label, "->", String(f()));
  } catch (e) {
    console.log(label, "threw", (e as Error).constructor.name);
  }
};

class Counter {
  #n = 1;
  #tags: string[] = ["t"];
  #ok(v: number) { return v > 0; }
  bump(v: number) { if (this.#ok(v)) this.#n += v; return this.#n; }
  tag() { this.#tags.push("u"); return this.#tags.length; }
  peek() { return this.#n; }
}
const c = new Counter();
for (let i = 0; i < 5; i++) c.bump(i);
class SameNames {
  #n = "other";
  #tags = 3;
  #ok() { return false; }
  use() { return this.#n + this.#tags + this.#ok(); }
}
console.log(c.bump(1), c.tag(), c.peek(), new SameNames().use());
for (const [label, target] of [
  ["plain object", {}], ["same names", new SameNames()], ["proxy", new Proxy(new Counter(), {})],
  ["the class", Counter], ["the prototype", Counter.prototype], ["from the prototype", Object.create(Counter.prototype)],
  ["from an instance", Object.create(c)], ["undefined", undefined], ["null", null], ["number", 5], ["array", [1]],
  ["function", () => 1], ["set prototype", Object.setPrototypeOf({ n: 1 }, Counter.prototype)],
] as [string, any][]) {
  attempt("bump on " + label, () => Counter.prototype.bump.call(target, 1));
  attempt("tag on " + label, () => Counter.prototype.tag.call(target));
  attempt("peek on " + label, () => Counter.prototype.peek.call(target));
}

// Only the known receivers: no call hands the methods another object.
class Quiet {
  #first = 1;
  #second = 2;
  sum() { return this.#first + this.#second; }
}
console.log(new Quiet().sum());

// A field read before its place in the construction.
class Early {
  #a = 1;
  b = this.#late();
  #c = 5;
  #late() { return this.#a + this.#c; }
  read() { return this.#a + this.#c; }
}
attempt("before its initializer", () => new Early().read());
class EarlyClosure {
  #run = () => this.#late;
  now = [this.#run].map((f) => f());
  #late = 5;
  read() { return this.#late; }
}
attempt("through a closure", () => new EarlyClosure().read());
let leaked: any;
class Leaks {
  self = (leaked = this);
  boom = fail();
  #x = 1;
  read() { return this.#x; }
}
let failing = true;
function fail() { if (failing) throw new RangeError("stop"); return 1; }
attempt("construction that stops", () => new Leaks());
attempt("the object it leaves", () => leaked.read());
failing = false;
attempt("construction that ends", () => new Leaks().read());

// An override that runs before the fields of its class exist.
class Base {
  size: number;
  constructor() { this.size = this.measure(); }
  measure() { return 0; }
}
class Derived extends Base {
  #w = 4;
  measure() { return this.#w; }
}
attempt("override in the base constructor", () => new Derived());
class Careful extends Base {
  #w = 4;
  measure() { return #w in this ? this.#w : -1; }
}
const careful = new Careful();
console.log(careful.size, careful.measure());

// Before super() returns, and an object the parent hands back.
class BeforeSuper extends Base {
  #p = 1;
  constructor() { const f = () => this.#p; attempt("before super", f); super(); console.log(f()); }
}
new BeforeSuper();
class Hands { constructor(o?: object) { if (o) return o; } }
class Stamps extends Hands {
  #s = 1;
  static read(o: any) { return ++o.#s; }
}
const plain = {};
new Stamps(plain);
console.log(Stamps.read(plain), Stamps.read(plain), Stamps.read(new Stamps()));
attempt("stamped twice", () => new Stamps(plain));
attempt("never stamped", () => Stamps.read({}));
attempt("Object.create of a stamped one", () => Stamps.read(Object.create(plain)));

// Statics of the class and of a subclass.
class Statics {
  static #s = 1;
  #i = 2;
  static next() { return ++this.#s; }
  static of(o: any) { return o.#i; }
}
class SubStatics extends Statics {}
console.log(Statics.next(), Statics.of(new Statics()), Statics.of(new SubStatics()));
attempt("static through a subclass", () => SubStatics.next());
attempt("instance field of the class", () => Statics.of(Statics));

// One source class evaluated twice.
const make = () => class { #k = 1; static read(o: any) { return o.#k; } };
const One = make(), Two = make();
console.log(One.read(new One()), Two.read(new Two()));
attempt("another evaluation", () => One.read(new Two()));
const made: any[] = [];
for (let i = 0; i < 2; i++) {
  class InLoop { #q = i; read() { return this.#q; } }
  made.push(InLoop);
}
console.log(new made[0]().read(), new made[1]().read());
attempt("another round of the loop", () => made[0].prototype.read.call(new made[1]()));
