// R-CLASS-KEYS-IMAGE under a scheduled moving GC: class instances and
// literals whose keys lists are image constants are born inside an
// allocating loop (at i == 10) and read back after it. Identity checks: two
// objects of the same keys agree on keys, order and descriptors with a fresh
// one; a key-reordered twin keeps its own order; a worker agent builds the
// same shapes and sends back what it sees.
import { Worker, isMainThread, parentPort } from "node:worker_threads";
class Pair { left = 0; right = ""; }
class Triple { x = 0; y = 0; z = 0; }
const lit3 = (i: number) => ({ alpha: i, beta: "b" + i, gamma: [i] });
const twin3 = (i: number) => ({ gamma: [i], beta: "b" + i, alpha: i });
const keysOf = (o: any) => Object.keys(o).join(",");
const descOf = (o: any) =>
  Object.getOwnPropertyNames(o).map((k) => {
    const d = Object.getOwnPropertyDescriptor(o, k)!;
    return k + ":" + (d.writable ? "w" : "") + (d.enumerable ? "e" : "") + (d.configurable ? "c" : "");
  }).join(" ");
function run(tag: string) {
  let keep: any = null, lit: any = null, pair: any = null, tri: any = null, twin: any = null, other: any = null;
  for (let i = 0; i < 400000; i++) {
    keep = { v: i, next: i % 64 === 0 ? null : keep, s: "s" + i };
    if (i === 10) {
      lit = lit3(i);
      pair = new Pair();
      pair.left = i;
      pair.right = "r" + i;
      tri = new Triple();
      tri.z = i;
      twin = twin3(i);
      other = { alpha: "x", beta: i, gamma: null };
    }
  }
  const out: string[] = [];
  out.push([tag, keysOf(lit), lit.alpha, lit.beta, lit.gamma[0]].join(" "));
  out.push([tag, keysOf(pair), pair.left, pair.right, keysOf(new Pair()) === keysOf(pair), pair instanceof Pair].join(" "));
  out.push([tag, keysOf(tri), JSON.stringify(tri), descOf(tri) === descOf(new Triple())].join(" "));
  out.push([tag, keysOf(twin), JSON.stringify(twin), keysOf(twin) === keysOf(lit)].join(" "));
  out.push([tag, keysOf(other), JSON.stringify(other), keysOf(other) === keysOf(lit3(0)), descOf(other) === descOf(lit)].join(" "));
  const sp = { ...pair, extra: 1 };
  out.push([tag, keysOf(sp), JSON.stringify(Object.assign({}, tri)), "last", keep.v].join(" "));
  return out;
}
if (isMainThread) {
  for (const l of run("main")) console.log(l);
  const w = new Worker(new URL(import.meta.url));
  await new Promise<void>((resolve) => {
    w.on("message", (m: any) => {
      for (const l of m.lines) console.log(l);
      console.log("worker obj", keysOf(m.obj), JSON.stringify(m.obj), keysOf(m.obj) === keysOf(lit3(0)));
      w.terminate().then(() => resolve());
    });
  });
} else {
  parentPort!.postMessage({ lines: run("worker"), obj: lit3(7) });
}
