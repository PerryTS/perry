// R-STATICNAME: a class's static members live on the class object, its
// instance fields on the instance. A static named like an instance field
// never changes the instance (keys, order, values), and each lookup finds
// its own member. Neighbours: a prototype method or accessor named like a
// constructor store, inherited statics, statics named like class object
// builtins.

// The AWFY DeltaBlue shape: `static value()` beside `this.value`.
class Variable {
  constructor(name: string, initial: number) {
    this.name = name;
    this.value = initial;
    this.mark = 0;
  }
  static value(name: string, v: number): Variable {
    const o = new Variable(name, 0);
    o.value = v;
    return o;
  }
}
let s = 0;
for (let i = 0; i < 1000; i++) {
  const v = Variable.value("v" + (i % 3), i);
  v.mark = v.value & 1;
  s += v.value + v.mark;
}
const v1 = Variable.value("a", 7);
console.log("variable", s, v1.value, v1.mark, Object.keys(v1).join(","));
console.log("static is a fn", typeof Variable.value, Object.prototype.hasOwnProperty.call(v1, "value"));

// Static accessors, fields and blocks named like instance fields.
let setterSeen = -1;
class Acc {
  constructor() { this.value = 1; }
  static get value(): number { return 100; }
  static set value(x: number) { setterSeen = x; }
}
const a = new Acc();
a.value = 2;
(Acc as any).value = 5;
console.log("acc", a.value, (Acc as any).value, setterSeen, Object.keys(a).join(","));

class Fld {
  static value = 9;
  constructor() { this.value = 3; }
}
class Blk {
  constructor() { this.value = 4; }
  static { (this as any).value = 11; }
}
console.log("fld", new Fld().value, (Fld as any).value, new Blk().value, (Blk as any).value);

// Statics named like class object builtins (`name`, `length`).
class Builtins {
  constructor(n: string) { this.name = n; this.length = n.length; }
  static name(): string { return "static name"; }
  static length(): number { return -1; }
}
const b = new Builtins("abc");
console.log("builtins", b.name, b.length, (Builtins as any).name(), (Builtins as any).length(), Object.keys(b).join(","));

// A static named like a prototype method: each lookup finds its own.
class Run {
  x = 1;
  run(): number { return this.x; }
  static run(): number { return 2; }
}
console.log("run", new Run().run(), Run.run());

// Inherited statics resolve through the constructor chain; the subclass
// instance keeps its own field. A static only in the subclass too.
class A { static value(): number { return 1; } }
class B extends A {
  constructor() { super(); this.value = 2; }
}
class C {
  constructor() { this.value = 3; }
}
class D extends C { static value(): number { return 4; } }
const bb = new B();
const dd = new D();
console.log("inherit", bb.value, B.value(), dd.value, D.value(), Object.keys(bb).join(","), Object.keys(dd).join(","));

// A prototype accessor pair named like a constructor store: the store
// runs the setter and makes no own key.
class Setter {
  _v = 0;
  constructor() { (this as any).value = 6; }
  get value(): number { return this._v * 10; }
  set value(x: number) { this._v = x; }
}
const st = new Setter();
console.log("setter", st.value, st._v, Object.keys(st).join(","), Object.prototype.hasOwnProperty.call(st, "value"));

// A prototype method named like a constructor store: the store makes an
// own data property that shadows the method.
class Shadow {
  mark = 0;
  constructor() { (this as any).value = 8; }
  value(): number { return 5; }
}
const sh = new Shadow();
console.log("shadow", (sh as any).value, typeof Shadow.prototype.value, Object.keys(sh).join(","));
let t = 0;
for (let i = 0; i < 100; i++) { const o: any = new Shadow(); o.value = o.value + i; t += o.value; }
console.log("shadow loop", t);
