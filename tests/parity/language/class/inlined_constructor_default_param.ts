// A constructor's parameter with a numeric default that a closure shares keeps
// the default when `super()` or a `new` in another body passes no value for it.
class Base {
  read: () => number;
  first: number;
  constructor(n = 1) {
    this.read = () => n;
    this.first = this.read();
  }
}
class Forwards extends Base {
  constructor(k?: number) {
    super(k);
  }
}
class Omits extends Base {
  constructor() {
    super();
  }
}
class Implicit extends Base {}
class Below extends Forwards {
  own = 7;
}
const show = (name: string, b: Base) => console.log(name, b.first, b.read(), JSON.stringify(b));
show("forwards", new Forwards());
show("forwards undefined", new Forwards(undefined));
show("forwards value", new Forwards(4));
show("omits", new Omits());
show("implicit", new Implicit());
show("below", new Below());

// The derived constructor has a captured default of its own.
class Both extends Base {
  mine: () => number;
  constructor(m = 5) {
    super(m);
    this.mine = () => m;
  }
}
const both = new Both();
console.log("both", both.first, both.mine(), new Both(8).first);

// The closure steps the parameter.
class Counter {
  next: () => number;
  constructor(start = 10) {
    this.next = () => start++;
  }
}
class Counts extends Counter {
  constructor(from?: number) {
    super(from);
  }
}
const c = new Counts();
console.log("steps", c.next(), c.next(), new Counts(3).next());

// The object never leaves the function that makes it.
function local(): number {
  const o = new Forwards();
  return o.first + 1;
}
console.log("local", local());

// Constructed in a closure, and by a constructor's own closure.
const make = () => new Omits();
console.log("closure", make().first);
class Node2 {
  depth: () => number;
  child: () => Node2;
  constructor(d = 2) {
    this.depth = () => d;
    this.child = () => (d > 5 ? new Node2(d - 1) : new Node2());
  }
}
class Leaf extends Node2 {
  constructor(d?: number) {
    super(d);
  }
}
console.log("own closure", new Leaf(9).child().depth(), new Leaf().child().depth(), new Leaf().depth());

// Two levels of explicit constructors, defaults on both.
class Top {
  v: number;
  constructor(a = 1, b = a + 1) {
    const sum = () => a + b;
    this.v = sum();
  }
}
class Mid extends Top {
  constructor(a?: number, b = 20) {
    const keep = () => b;
    super(a, keep());
  }
}
class Low extends Mid {
  constructor(a?: number, b?: number) {
    super(a, b);
  }
}
console.log("levels", new Low().v, new Low(3).v, new Low(3, 4).v, new Mid().v);

// No inheritance: `new` in a method, a closure, a field initializer, a static.
class Plain {
  v: number;
  later: () => Promise<number>;
  constructor(n = 1) {
    const get = () => n;
    this.v = get();
    this.later = async () => n + 1;
  }
  static make() {
    return new Plain();
  }
}
class Holder {
  field = new Plain();
  method() {
    const p = new Plain();
    return p.v;
  }
}
const arrow = () => {
  const p = new Plain();
  return p.v;
};
console.log("new", new Holder().field.v, new Holder().method(), arrow(), Plain.make().v);
Plain.make().later().then((v) => console.log("async", v));
