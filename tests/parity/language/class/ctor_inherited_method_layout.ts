// RULEM1: a constructor's `this.m()` runs the method the instance under
// construction finds through ITS class's prototype chain (the `new` target),
// not the method of the class whose constructor text holds the call. The
// stores the method makes land between the constructor's stores, in run order.

const seen: string[] = [];

class TaskState {
  packetPending: boolean;
  taskWaiting: boolean;
  constructor() {
    this.packetPending = false;
    this.taskWaiting = false;
  }
  setPacketPending(b: boolean) {
    this.packetPending = b;
  }
  setTaskWaiting(b: boolean) {
    this.taskWaiting = b;
  }
}

class Tcb extends TaskState {
  link: any;
  handle: any;
  fn: any;
  constructor(link: any, h: any, fn: any) {
    super();
    this.link = link;
    this.setPacketPending(h > 0);
    this.setTaskWaiting(false);
    this.handle = h;
    this.fn = fn;
  }
  run() {
    return this.fn(this.handle);
  }
}

// Key order: the parent's method adds `b` between `a` and `c`.
class Pk {
  p = 0;
  put() {
    (this as any).b = 2;
  }
}
class Ck extends Pk {
  constructor() {
    super();
    (this as any).a = 1;
    this.put();
    (this as any).c = 3;
  }
}

// Override: `new Dov()` runs Cov's constructor, whose `this.m()` finds
// Dov's override; it sees the half-built instance and adds `z`, not `b`.
class Pov {
  m() {
    (this as any).b = 2;
  }
}
class Cov extends Pov {
  constructor() {
    super();
    this.m();
    (this as any).c = 3;
  }
}
class Dov extends Cov {
  constructor() {
    super();
    (this as any).d = 4;
  }
  m() {
    seen.push(JSON.stringify(this));
    (this as any).z = 9;
  }
}

// Grandparent method, reached through a middle class.
class Gp {
  init() {
    (this as any).g = "g";
  }
}
class Mid extends Gp {}
class Leaf extends Mid {
  constructor() {
    super();
    (this as any).before = 1;
    this.init();
    (this as any).after = 2;
  }
}

// The parent's method replaced on its prototype after the classes exist.
class Pre {
  m() {
    (this as any).b = "old";
  }
}
class Cre extends Pre {
  constructor() {
    super();
    this.m();
    (this as any).c = 3;
  }
}

const n = Number(process.argv[2] ?? "1");
const t = new Tcb(null, n, (x: number) => x + 1);
console.log(Object.keys(t).join(","), t.run(), JSON.stringify(t, ["packetPending", "taskWaiting", "handle"]));
const ts: Tcb[] = [];
for (let i = 0; i < 1000; i++) ts.push(new Tcb(i, i % 3, (x: number) => x * 2));
let sum = 0;
for (const x of ts) sum += x.run() + (x.packetPending ? 1 : 0);
console.log(sum);

const k = new Ck();
console.log(Object.keys(k).join(","), JSON.stringify(k));

const c = new Cov();
const d = new Dov();
console.log(Object.keys(c).join(","), JSON.stringify(c));
console.log(Object.keys(d).join(","), JSON.stringify(d), seen.join("|"));
console.log("b" in d, (d as any).z, (c as any).z);

const l = new Leaf();
console.log(Object.keys(l).join(","), JSON.stringify(l));

const r1 = new Cre();
(Pre.prototype as any).m = function (this: any) {
  this.replaced = true;
  seen.push(Object.keys(this).join(","));
};
const r2 = new Cre();
console.log(Object.keys(r1).join(","), Object.keys(r2).join(","), JSON.stringify(r2), seen[seen.length - 1]);
