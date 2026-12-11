// R-CLASS-PROTO-IMAGE under a scheduled moving GC: declared class
// prototypes whose key lists are image cells are born inside an allocating
// loop (first `new` at i == 10, one class only after the loop) and read back
// after it: own key order, descriptors, method calls, a twin with the same
// member names, a subclass, a prototype mutated after birth, and a worker
// agent that births the same prototypes and sends back what it sees.
import { Worker, isMainThread, parentPort } from "node:worker_threads";
class Node2 {
  v: number;
  constructor(v: number) {
    this.v = v;
  }
  get double() {
    return this.v * 2;
  }
  inc() {
    return this.v + 1;
  }
  name() {
    return "n" + this.v;
  }
}
class Twin2 {
  v: number;
  constructor(v: number) {
    this.v = v;
  }
  get double() {
    return -this.v;
  }
  inc() {
    return this.v - 1;
  }
  name() {
    return "t" + this.v;
  }
}
class Leaf extends Node2 {
  name() {
    return "leaf " + super.name();
  }
  extra() {
    return this.double + 100;
  }
}
class After {
  a() {
    return 1;
  }
  b() {
    return 2;
  }
}
const descOf = (o: any) =>
  Object.getOwnPropertyNames(o)
    .map((k) => {
      const d = Object.getOwnPropertyDescriptor(o, k)!;
      return k + ":" + (d.get ? "g" : "") + (d.writable ? "w" : "") + (d.enumerable ? "e" : "") + (d.configurable ? "c" : "");
    })
    .join(" ");
function run(tag: string) {
  let keep: any = null,
    n: any = null,
    t: any = null,
    f: any = null;
  for (let i = 0; i < 400000; i++) {
    keep = { v: i, next: i % 64 === 0 ? null : keep, s: "s" + i };
    if (i === 10) {
      n = new Node2(i);
      t = new Twin2(i);
      f = new Leaf(i);
    }
    if (i === 200000) (Node2.prototype as any).late = function () {
      return "late " + this.v;
    };
  }
  const after = new After();
  const out: string[] = [];
  out.push([tag, descOf(Node2.prototype), n.inc(), n.name(), n.double, n.late()].join(" "));
  out.push([tag, descOf(Twin2.prototype), t.inc(), t.name(), t.double].join(" "));
  out.push([tag, descOf(Leaf.prototype), f.name(), f.extra(), f.late(), f instanceof Node2].join(" "));
  out.push([tag, descOf(After.prototype), after.a() + after.b(), "last", keep.v].join(" "));
  out.push([tag, JSON.stringify(Object.keys(Node2.prototype)), JSON.stringify(Object.keys(n))].join(" "));
  return out;
}
if (isMainThread) {
  for (const l of run("main")) console.log(l);
  const w = new Worker(new URL(import.meta.url));
  await new Promise<void>((resolve) => {
    w.on("message", (m: any) => {
      for (const l of m) console.log(l);
      w.terminate().then(() => resolve());
    });
  });
} else {
  parentPort!.postMessage(run("worker"));
}
