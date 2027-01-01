// A private getter read in a loop runs the getter of the declaring class for
// every receiver with its brand, and throws for every other one.
class A {
  n: any;
  #count = 0;
  constructor(n: any) { this.n = n; }
  get #v(): any { this.#count++; return this.n; }
  get #both(): any { return "get " + this.n; }
  set #both(x: any) { this.n = x; }
  set #only(x: any) { this.n = x; }
  get #fails(): any { if (this.n === 3) throw new RangeError("three"); return this.n; }
  get #grows(): any { (this as any)["k" + this.#count] = this.#count++; return Object.keys(this).length; }
  get #makes(): any { const a: any[] = []; for (let i = 0; i < 200; i++) a.push({ i, s: "x" + i }); return { a, n: this.n }; }
  static get #s(): any { return "static " + this.name; }
  static get #same(): any { return 1; }
  static read(o: any): any { return o.#v; }
  static readBoth(o: any): any { return o.#both; }
  static readOnly(o: any): any { return o.#only; }
  static readFails(o: any): any { return o.#fails; }
  static readGrows(o: any): any { return o.#grows; }
  static readMakes(o: any): any { return o.#makes; }
  static readStatic(o: any): any { return o.#s; }
  static update(o: any): any { o.#both += "!"; return o.n; }
  static count(o: any): any { return o.#count; }
  static optional(o: any): any { return o?.#v; }
  own(): any { return this.#v; }
  statement(): any { this.#v; this.#v; return this.#count; }
  arrow(): any { return [1, 2].map(() => this.#v); }
}
class B extends A { extra = 1; get v(): any { return "public"; } }
class C extends B { a = 1; b = 2; c = 3; d = 4; e = 5; f = 6; g = 7; h = 8; }

const tell = (name: string, f: () => any) => {
  let out: any;
  try { out = f(); } catch (e: any) { out = e.name + (e instanceof RangeError ? " " + e.message : ""); }
  console.log(name, typeof out === "object" ? JSON.stringify(out) : out);
};

const receivers: any[] = [new A(1), new B("two"), new C(3), new A(null), new C(undefined), new B({ x: 1 })];
for (let round = 0; round < 3; round++)
  for (const o of receivers) {
    tell("read", () => A.read(o));
    tell("own", () => o.own());
    tell("both", () => A.readBoth(o));
    tell("fails", () => A.readFails(o));
    tell("statement", () => o.statement());
    tell("arrow", () => o.arrow());
    tell("grows", () => A.readGrows(o));
    tell("count", () => A.count(o));
  }

// One read site: receivers with and without the brand in turn.
const others: any[] = [{}, { n: 1 }, null, undefined, 1, "s", A, A.prototype, Object.create(new A(1)), new Proxy(new A(1), {}), [], () => 1];
for (const o of others) {
  tell("before", () => A.read(receivers[0]));
  tell("no brand", () => A.read(o));
  tell("after", () => A.read(receivers[1]));
  tell("optional", () => A.optional(o));
}
tell("setter only", () => A.readOnly(receivers[0]));
tell("static", () => A.readStatic(A));
tell("static of a subclass", () => A.readStatic(B));
tell("update", () => A.update(receivers[0]));

// The getter allocates while the caller holds other values.
let sum = 0;
for (let i = 0; i < 3000; i++) {
  const o = new A("n" + i), made = A.readMakes(o);
  if (made.n !== o.n || made.a[199].s !== "x199") throw new Error("lost at " + i);
  sum += made.a.length;
}
console.log(sum);

// A prototype change does not reach a private getter.
Object.setPrototypeOf(receivers[0], null);
tell("without a prototype", () => A.read(receivers[0]));
Object.freeze(receivers[1]);
tell("frozen", () => A.readBoth(receivers[1]));
Object.defineProperty(B.prototype, "#v", { get() { return "wrong"; } });
tell("a public name", () => A.read(new B(5)));

// One class text, evaluated more than once: each has its own getter.
const make = (tag: string) => class {
  n = tag;
  get #v(): any { return tag + " " + this.n; }
  static read(o: any): any { return o.#v; }
};
const X = make("x");
tell("x", () => X.read(new X()));
tell("x", () => X.read(new X()));
const Y = make("y");
for (let i = 0; i < 3; i++) {
  tell("x of x", () => X.read(new X()));
  tell("y of y", () => Y.read(new Y()));
  tell("x of y", () => X.read(new Y()));
  tell("y of x", () => Y.read(new X()));
}

// The getter of an outer and of an inner class with the same names.
class Outer {
  get #v(): any { return "outer"; }
  run(): any {
    const outer = this;
    class Inner { get #v(): any { return "inner"; } read(): any { return this.#v; } seen(): any { return outer.look(); } }
    const inner = new Inner();
    return [inner.read(), inner.seen(), this.#v];
  }
  look(): any { return this.#v; }
}
for (let i = 0; i < 3; i++) tell("nested", () => new Outer().run());

// Before super() has returned there is no brand.
class Early { constructor(f: any) { f?.(this); } }
class Late extends Early {
  get #v(): any { return "late"; }
  static read(o: any): any { return o.#v; }
  constructor(f?: any) { super(f); }
}
tell("late", () => Late.read(new Late()));
tell("early", () => new Late((o: any) => Late.read(o)));
tell("late", () => Late.read(new Late()));

// A class declaration whose function runs again after its getter was read: the
// same read site then has objects of two classes, and only one has its brand.
function declare(tag: string): any {
  class K {
    n = 1;
    get #v(): any { return tag + this.n; }
    static read(o: any): any { return o.#v; }
    own(): any { return this.#v; }
  }
  return K;
}
const D1 = declare("first"), d1 = new D1();
for (let i = 0; i < 3; i++) tell("first alone", () => [D1.read(d1), d1.own()]);
const D2 = declare("second"), d2 = new D2();
for (let i = 0; i < 3; i++) {
  tell("first of first", () => [D1.read(d1), D1.read(new D1()), d1.own()]);
  tell("second of second", () => [D2.read(d2), d2.own()]);
  tell("first of second", () => D1.read(d2));
  tell("second of first", () => D2.read(d1));
}
