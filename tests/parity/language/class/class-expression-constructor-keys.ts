// A class expression and the declaration with the same body create the same
// own keys in the same order; a store that never runs leaves no key.
const kit = {
  show(label, o) {
    const forIn = [];
    for (const k in o) forIn.push(k);
    console.log(label, Object.keys(o).join(), forIn.join(), JSON.stringify(o));
    console.log(" ", "z" in o, "b" in o, Object.prototype.hasOwnProperty.call(o, "b"), JSON.stringify({ ...o }));
    delete o.a;
    o.a = "again";
    console.log(" ", Object.keys(o).join());
  },
};

var Node = class _Node {
  constructor(v) {
    this.isNode = true;
    if (v > 1) this.b = v;
    this.a = v;
    if (v > 100) this.z = v;
    if (v === 1) return;
    this.c = 3;
  }
};
class NodeDecl {
  constructor(v) {
    this.isNode = true;
    if (v > 1) this.b = v;
    this.a = v;
    if (v > 100) this.z = v;
    if (v === 1) return;
    this.c = 3;
  }
}

// The parent is known by a variable, by a declaration and only by a value.
const Kid = class extends Node {
  constructor(v) {
    super(v);
    this.kid = 1;
    this.isNode = "kid";
  }
};
const DeclKid = class extends NodeDecl {
  constructor(v) {
    super(v);
    this.kid = 1;
    this.isNode = "kid";
  }
};
const mixin = (Base) =>
  class extends Base {
    constructor(v) {
      super(v);
      this.mixed = v;
      this.a = "mixed";
    }
  };

for (const [name, C] of Object.entries({
  Node,
  NodeDecl,
  Kid,
  DeclKid,
  mixNode: mixin(Node),
  mixKid: mixin(Kid),
  mixTwice: mixin(mixin(NodeDecl)),
})) {
  for (const v of [1, 2]) kit.show(name + v, new C(v));
}

// A setter runs and a method of the same name is replaced: no key is made
// before its store.
const log = [];
const Setter = class {
  set b(x) {
    log.push("set " + x);
  }
};
const Own = class extends Setter {
  constructor() {
    super();
    this.a = typeof this.m;
    this.b = 1;
    this.m = 2;
  }
  m() {}
};
const mixedSetter = mixin(Own);
kit.show("own", new Own());
kit.show("mixedSetter", new mixedSetter(1));
console.log(log.join());

// The binding holds another class when the second child is defined.
let Swap = class {
  constructor() {
    this.a = 1;
    this.b = 2;
  }
};
const first = class extends Swap {
  constructor() {
    super();
    this.c = 3;
  }
};
Swap = class {
  constructor() {
    this.b = 1;
    this.a = 2;
  }
};
const second = class extends Swap {
  constructor() {
    super();
    this.c = 3;
  }
};
kit.show("first", new first());
kit.show("second", new second());
