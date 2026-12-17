// A constructor's field stores past a prototype that holds many computed-key
// methods (an overflow table, as three.js's Node.prototype gets): a setter,
// a non-writable property or a frozen prototype that names a field still
// intercepts the store, however it got there and whenever it was added;
// deleting it lets the plain store through again. Run with a short and a
// long prototype.

const log: string[] = [];
// The prototype a SubC constructor gives a setter for `b` before its
// super() call, once (set by `run`).
let armP: any = null;
function arm(): void {
  if (armP !== null) {
    const p = armP;
    armP = null;
    Object.defineProperty(p, "b", {
      set(v: number) {
        log.push("b-setter " + v);
      },
      configurable: true,
    });
  }
}

class Base1 {
  [k: string]: any;
  set upd(v: number) {
    log.push("upd=" + v);
  }
  constructor() {
    this.a = 1;
    this.b = 2;
    this.c = 3;
    this.d = 4;
    this.e = 5;
    this.f = 6;
  }
  peek(): number {
    return 1;
  }
}
class SubA1 extends Base1 {
  constructor() {
    super();
    this.g = 7;
  }
}
class SubB1 extends Base1 {
  constructor() {
    super();
    this.h = 8;
  }
}
class SubC1 extends Base1 {
  constructor() {
    arm();
    super();
    this.i = 9;
  }
}

class Base2 {
  [k: string]: any;
  set upd(v: number) {
    log.push("upd=" + v);
  }
  constructor() {
    this.a = 1;
    this.b = 2;
    this.c = 3;
    this.d = 4;
    this.e = 5;
    this.f = 6;
  }
  peek(): number {
    return 1;
  }
}
class SubA2 extends Base2 {
  constructor() {
    super();
    this.g = 7;
  }
}
class SubB2 extends Base2 {
  constructor() {
    super();
    this.h = 8;
  }
}
class SubC2 extends Base2 {
  constructor() {
    arm();
    super();
    this.i = 9;
  }
}

class Base3 {
  [k: string]: any;
  #hidden = 1;
  set upd(v: number) {
    log.push("upd=" + v);
  }
  constructor() {
    this.a = 1;
    this.b = 2;
    this.c = 3;
    this.d = 4;
    this.e = 5;
    this.f = 6;
  }
  #secret(): number {
    return this.#hidden;
  }
  peek(): number {
    return this.#secret();
  }
}
class SubA3 extends Base3 {
  constructor() {
    super();
    this.g = 7;
  }
}
class SubB3 extends Base3 {
  constructor() {
    super();
    this.h = 8;
  }
}
class SubC3 extends Base3 {
  constructor() {
    arm();
    super();
    this.i = 9;
  }
}

function run(n: number, Base: any, SA: any, SB: any, SC: any, label: string): void {
  log.length = 0;
  const P: any = Base.prototype;
  for (let i = 0; i < n; i++) {
    P["m" + i] = function () {
      return i;
    };
  }
  P.zz = 1;
  delete P.zz;
  const own = (o: any) =>
    Object.keys(o)
      .map((k) => k + ":" + o[k])
      .join(",");
  const tryNew = (C: any, label: string) => {
    try {
      const o = new C();
      log.push(label + " " + own(o) + " peek=" + o.peek());
    } catch (e: any) {
      log.push(label + " " + (e && e.constructor && e.constructor.name));
    }
  };
  for (let i = 0; i < 3; i++) tryNew(SA, "plain");

  // A setter added between two constructions intercepts the store.
  Object.defineProperty(P, "c", {
    set(v: number) {
      log.push("c-setter " + v);
    },
    get() {
      return "pc";
    },
    configurable: true,
  });
  tryNew(SA, "setter-c");
  tryNew(SB, "setter-c-b");
  // Deleting it lets the plain store through again.
  delete P.c;
  tryNew(SA, "deleted-c");

  // A non-writable data property throws the strict store.
  Object.defineProperty(P, "e", { value: "pe", writable: false, configurable: true });
  tryNew(SB, "readonly-e");
  delete P.e;
  tryNew(SB, "deleted-e");

  // A method key redefined as an accessor through defineProperty.
  P.f = function () {
    return "method f";
  };
  tryNew(SA, "method-f");
  Object.defineProperty(P, "f", {
    set(v: number) {
      log.push("f-setter " + v);
    },
    configurable: true,
  });
  tryNew(SA, "accessor-f");
  delete P.f;

  // Added inside a constructor, before the stores of the next object.
  armP = P;
  tryNew(SC, "inside-ctor");
  tryNew(SC, "inside-ctor-2");
  delete P.b;
  tryNew(SC, "deleted-b");

  // A setter on the middle prototype, through Object.setPrototypeOf.
  const mid: any = Object.create(P);
  for (let i = 0; i < n; i++) mid["x" + i] = i;
  Object.defineProperty(mid, "d", {
    set(v: number) {
      log.push("mid-d-setter " + v);
    },
    configurable: true,
  });
  Object.setPrototypeOf(SB.prototype, mid);
  tryNew(SB, "setproto-d");
  Object.setPrototypeOf(SB.prototype, P);
  tryNew(SB, "setproto-back");

  // The same through a middle prototype that holds a table of its own.
  const mid2: any = Object.create(P);
  for (let i = 0; i < n; i++) mid2["y" + i] = i;
  mid2.zz = 1;
  delete mid2.zz;
  tryNew(SB, "mid2-before");
  Object.setPrototypeOf(SB.prototype, mid2);
  tryNew(SB, "mid2-plain");
  Object.defineProperty(mid2, "h", { value: "mh", writable: false, configurable: true });
  tryNew(SB, "mid2-readonly-h");
  delete mid2.h;
  tryNew(SB, "mid2-deleted-h");
  Object.setPrototypeOf(SB.prototype, P);

  // The setter again after its deletion (a new entry past the old one's
  // place), kept while the prototype grows and after most of its keys are
  // deleted and the rest moved together.
  Object.defineProperty(P, "c", {
    set(v: number) {
      log.push("c-setter-2 " + v);
    },
    configurable: true,
  });
  tryNew(SA, "readded-c");
  for (let i = 0; i < n; i++) P["w" + i] = i;
  tryNew(SA, "grown-c");
  for (let i = 0; i < n; i++) delete P["w" + i];
  for (let i = 0; i < n; i += 2) delete P["m" + i];
  P.yy = 1;
  tryNew(SA, "shrunk-c");
  tryNew(SB, "shrunk-c-b");
  delete P.c;
  tryNew(SA, "shrunk-deleted-c");

  // An accessor with no setter throws the strict store.
  Object.defineProperty(P, "a", {
    get() {
      return "ga";
    },
    configurable: true,
  });
  tryNew(SB, "getter-a");
  delete P.a;
  tryNew(SB, "deleted-a");

  // A symbol-keyed accessor names no field.
  Object.defineProperty(P, Symbol.for("c"), {
    set(v: number) {
      log.push("symbol-setter " + v);
    },
    configurable: true,
  });
  tryNew(SA, "symbol-c");

  // The existing setter upd is named by no field: plain stores.
  const u = new SA();
  u.upd = 5;
  log.push("upd own=" + Object.prototype.hasOwnProperty.call(u, "upd"));

  // A frozen prototype: its data keys are non-writable.
  P.a = "proto-a";
  Object.freeze(P);
  tryNew(SA, "frozen-a");
  tryNew(SB, "frozen-a-b");

  console.log(label + " n=" + n);
  for (const line of log) console.log("  " + line);
}

// Plain prototypes, short and long; a long one that holds private names.
run(2, Base1, SubA1, SubB1, SubC1, "plain");
run(300, Base2, SubA2, SubB2, SubC2, "plain");
run(300, Base3, SubA3, SubB3, SubC3, "private");
