// `new K(…)` where K is a value: a site that has resolved its class once
// constructs it directly. Everything the constructor can see stays the same.
import { Worker, isMainThread, parentPort } from "node:worker_threads";
import { fileURLToPath } from "node:url";

const say = (...x: any[]) => console.log(...x.map((v) => (typeof v === "string" ? v : JSON.stringify(v))));
const attempt = (f: () => any) => {
  try {
    return f();
  } catch (e: any) {
    return e.constructor.name;
  }
};

function classes() {
  const d = { k: 1 };
  const e = [1];
  class A { x: any; constructor(x?: any) { this.x = x; } }
  class B extends A { y = 1; constructor(x?: any) { super(x); } }
  class C { x: any; d = d; e: any; constructor(x?: any) { this.x = x; this.e = e; } }
  class D extends C { f: any; constructor(x?: any) { super(x); this.f = d.k; } }
  class Rest { all: any; constructor(x?: any, y = 2, ...z: any[]) { this.all = [x, y, z]; } }
  class Args { n: any; constructor(_x?: any) { this.n = [arguments.length, arguments[1]]; } }
  class Implicit extends C {}
  class Empty {}
  return [A, B, C, D, Rest, Args, Implicit, Empty] as any[];
}

if (!isMainThread) {
  const one = (K: any, x: any) => new K(x);
  const all = classes();
  const out: any[] = [];
  for (let i = 0; i < 3; i++) for (const K of all) out.push(one(K, i));
  parentPort!.postMessage(JSON.stringify(out));
} else {
  // Fewer and more arguments than parameters; one site for each class, then one for all.
  for (const K of classes()) {
    const zero = (K: any) => new K();
    const one = (K: any, x: any) => new K(x);
    const three = (K: any, x: any, y: any, z: any) => new K(x, y, z);
    const spread = (K: any, ...x: any[]) => new K(...x);
    for (let i = 0; i < 3; i++) {
      const v = one(K, i);
      say(K.name, v, zero(K), three(K, 1, 2, 3), spread(K, 1, 2, 3, 4), v instanceof K, Object.getPrototypeOf(v) === K.prototype);
    }
  }
  const mixed = (K: any, x: any) => new K(x);
  for (let i = 0; i < 3; i++) for (const K of [...classes(), Array, function Q(this: any, x: any) { this.q = x; }]) say(mixed(K, 3));

  // What a constructor returns.
  {
    const box = { b: 1 };
    const list = [7];
    class R { x: any; constructor(x: any) { this.x = x; if (x === 1) return box as any; if (x === 2) return list as any; } }
    class P { x: any; constructor(x: any) { this.x = x; if (x === 1) return 5 as any; if (x === 2) return undefined as any; } }
    class V extends R { constructor(x: any) { if (x === 1) return box as any; if (x !== 2) super(x); } }
    class W extends P { constructor(x: any) { super(0); if (x === 1) return 5 as any; } }
    for (const K of [R, P, V, W]) {
      const one = (K: any, x: any) => new K(x);
      for (let i = 0; i < 4; i++) say(K.name, attempt(() => one(K, i)));
    }
  }

  // new.target, inside and after.
  {
    const cap = { c: 1 };
    const one = (K: any, x: any) => new K(x);
    class N { t: any; c: any; i: any; constructor(x: any) { this.t = new.target.name; this.c = cap; this.i = x > 0 ? one(N, x - 1).t : "end"; } }
    class O extends N { o: any; constructor(x: any) { super(x); this.o = new.target === O; } }
    for (let i = 0; i < 3; i++) say(one(N, i), one(O, i), Reflect.construct(N, [i], O));
    function outer() { const v = one(N, 0); return [v.t, new.target === undefined]; }
    function Ctor(this: any) { one(N, 1); this.same = new.target === Ctor; }
    say(outer(), new (Ctor as any)());
  }

  // Throws leave nothing behind.
  {
    const one = (K: any, x: any) => new K(x);
    class X { #p = 3; v: any; constructor(x: any) { if (x === 1) throw new RangeError("no"); this.v = this.#p + x; } }
    for (let i = 0; i < 4; i++) say(attempt(() => one(X, i)));
    function after() { try { one(X, 1); } catch {} return new.target === undefined; }
    say(after());
    let depth = 0;
    class Deep { constructor() { depth++; one(Deep, 0); } }
    say(attempt(() => one(Deep, 0)), depth > 100, one(X, 5));
  }

  // One class text evaluated twice: brands and captures belong to the evaluation.
  {
    const one = (K: any, x: any) => new K(x);
    const make = (v: any) => {
      let n = v;
      return class Pr { #a: any; n: any; static has(o: any) { return #a in o; } constructor(x: any) { this.#a = x + v; this.n = n++; } get a() { return this.#a; } };
    };
    const P1 = make(10);
    const P2 = make(20);
    for (let i = 0; i < 3; i++) {
      const p = one(P1, i);
      const q = one(P2, i);
      say(p.a, q.a, p, q, P1.has(p), P1.has(q), P2.has(q), p instanceof P1, p instanceof P2);
    }
  }

  // The parent and the prototype change after the site resolved the class.
  {
    const one = (K: any, x: any) => new K(x);
    class A { x: any; constructor(x: any) { this.x = x; } }
    class Y extends A { y: any; constructor(x: any) { super(x); this.y = 1; } }
    say(one(Y, 1), one(Y, 1));
    Object.setPrototypeOf(Y, class { z: any; constructor(x: any) { this.z = x; } });
    say(one(Y, 2), one(Y, 3));
    Object.setPrototypeOf(Y.prototype, { late: 1 });
    say((one(Y, 1) as any).late, one(Y, 1) instanceof A);
  }

  // Arguments, captures and `this` live across collections.
  {
    const one = (K: any, x: any) => new K(x);
    const keep: any[] = [];
    class Q { x: any; j: any; c: any; constructor(x: any) { const j: any[] = []; for (let i = 0; i < 40; i++) j.push({ i, s: `s${i}` }); this.x = x; this.j = j; this.c = keep; } }
    let bad = 0;
    for (let i = 0; i < 20000; i++) {
      const q = one(Q, { i });
      if (q.x.i !== i || q.j[39].s !== "s39" || q.c !== keep) bad++;
      if (i % 500 === 0) keep.push(q);
    }
    say(bad, keep.length, keep.every((q, i) => q.x.i === i * 500 && q.j.length === 40));
  }

  const w = new Worker(fileURLToPath(import.meta.url));
  w.on("message", (m) => say("worker", m));
}
