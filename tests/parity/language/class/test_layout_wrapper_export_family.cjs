// LAYOUT2: a subclass whose parent comes from a bundler module wrapper's
// export (`var { Vector } = require_som(); class Plan extends Vector`). The
// compiler may lay Plan out on Vector's family layout; every observable
// result must stay node's: enumeration order, inherited methods over both
// receivers, Reflect.construct / Object.create, a twice-written export, a
// rebound heritage local, a wrapper evaluated twice, a circular require
// (heritage undefined: TypeError) and a builtin parent.
var __commonJS = (cb, mod) => () => (mod || cb((mod = { exports: {} }).exports, mod), mod.exports);

var require_som = __commonJS(function (exports) {
  class Vector {
    constructor(size) {
      this.storage = new Array(size || 50);
      this.firstIdx = 0;
      this.lastIdx = 0;
    }
    append(e) {
      this.storage[this.lastIdx++] = e;
      return this;
    }
    size() {
      return this.lastIdx - this.firstIdx;
    }
    forEach(f) {
      for (let i = this.firstIdx; i < this.lastIdx; i++) f(this.storage[i]);
    }
    tag(on) {
      if (on) this.tagged = true;
      return this;
    }
  }
  exports.Vector = Vector;
});

var require_twice = __commonJS(function (exports) {
  class First { constructor() { this.first = 1; } }
  class Second { constructor() { this.second = 2; this.more = 3; } }
  exports.K = First;
  exports.K = Second;
});

var require_plan = __commonJS(function (exports) {
  var { Vector } = require_som();
  var { K } = require_twice();
  class Plan extends Vector {
    constructor() {
      super(15);
      this.mark = "p";
    }
    total() {
      let t = 0;
      this.forEach((x) => (t += x));
      return t;
    }
  }
  class FromTwice extends K {
    constructor() {
      super();
      this.own = 4;
    }
  }
  exports.Plan = Plan;
  exports.FromTwice = FromTwice;
});

var require_queue = __commonJS(function (exports) {
  var som = require_som();
  var Vector = som.Vector;
  class Queue extends Vector {
    constructor() {
      super(4);
      this.head = 0;
    }
  }
  exports.Queue = Queue;
});

var require_sub = __commonJS(function (exports) {
  var { Plan } = require_plan();
  class Sub extends Plan {
    constructor() {
      super();
      this.sub = true;
    }
  }
  exports.Sub = Sub;
});

var require_rebound = __commonJS(function (exports) {
  var { Vector } = require_som();
  class Alt {
    constructor() {
      this.alt = "a";
    }
  }
  if (globalThis.process) Vector = Alt;
  class Rebound extends Vector {
    constructor() {
      super();
      this.r = 1;
    }
  }
  exports.Rebound = Rebound;
});

// Not memoized: each call evaluates the body again, a new class each time.
var fresh = function (exports) {
  class Base {
    constructor() {
      this.b = 1;
    }
  }
  exports.Base = Base;
  return exports;
};

// Circular: a requires b while a's export is not yet written.
var require_a;
var require_b = __commonJS(function (exports) {
  var { A } = require_a();
  try {
    class B extends A {}
    exports.B = B;
  } catch (e) {
    exports.err = e.constructor.name + ": " + (A === undefined);
  }
});
require_a = __commonJS(function (exports) {
  var b = require_b();
  class A {
    constructor() {
      this.a = 1;
    }
  }
  exports.A = A;
  exports.fromB = b.err;
});

var require_arr = __commonJS(function (exports) {
  class List extends Array {
    constructor() {
      super();
      this.extra = 1;
    }
  }
  exports.List = List;
});

var { Vector } = require_som();
var { Plan, FromTwice } = require_plan();
var { Queue } = require_queue();
var { Sub } = require_sub();
var { Rebound } = require_rebound();

function show(label, o) {
  const keys = [];
  for (const k in o) keys.push(k);
  console.log(label, JSON.stringify(Object.keys(o)), keys.join(","), JSON.stringify(o, (k, v) => (Array.isArray(v) && k === "storage" ? v.length : v)));
}

const v = new Vector(3).append(1).append(2);
const p = new Plan().append(5).append(6).append(7);
const q = new Queue().append(9);
const s = new Sub().append(1);
show("vector", v);
show("plan", p);
show("queue", q);
show("sub", s);
// Inherited methods over every receiver class.
for (const o of [v, p, q, s]) console.log(o.constructor.name, o.size(), o.lastIdx, o.firstIdx, o instanceof Vector);
console.log("total", p.total(), s.total());
// A conditional key a parent method adds late.
p.tag(true);
v.tag(false);
q.tag(true);
show("plan tagged", p);
show("vector untagged", v);
show("queue tagged", q);
// Keys added after construction keep their order.
p.late = 1;
s.late2 = 2;
show("plan late", p);
show("sub late", s);
// Reflect.construct with another new.target, Object.create.
const r = Reflect.construct(Vector, [2], Plan);
show("reflect", r);
console.log(r instanceof Plan, r.size(), typeof r.total, r.mark);
const oc = Object.create(Plan.prototype);
show("create", oc);
console.log(oc.size(), oc instanceof Vector);
oc.storage = [1];
oc.lastIdx = 1;
oc.firstIdx = 0;
console.log(oc.size(), oc.total());
// The twice-written export: the child extends the second class.
show("fromTwice", new FromTwice());
// The rebound heritage local.
show("rebound", new Rebound());
// The wrapper body evaluated twice: two different parent classes.
const B1 = fresh({}).Base;
const B2 = fresh({}).Base;
class C1 extends B1 { constructor() { super(); this.c = 1; } }
class C2 extends B2 { constructor() { super(); this.c = 2; this.d = 3; } }
console.log(B1 === B2, JSON.stringify(new C1()), JSON.stringify(new C2()), new C1() instanceof B2);
// The circular require: B's heritage is undefined when b's body runs.
const a = require_a();
console.log("circular", a.fromB, typeof require_b().B);
// A builtin parent.
const { List } = require_arr();
const l = new List();
l.push(1, 2);
console.log(Array.isArray(l), l.length, l.extra, JSON.stringify(Object.keys(l)));
