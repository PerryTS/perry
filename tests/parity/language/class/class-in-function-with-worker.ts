// A worker evaluates the same factory while the main thread uses its own
// evaluations: neither thread sees the other's private names or methods.
import { Worker, isMainThread, parentPort, workerData } from "node:worker_threads";

function make(tag: string) {
  class A { m(x: number): any { return `${tag}.m${x}`; } }
  class B extends A {
    #v = tag;
    m(x: number) { return `B>${super.m(x)}`; }
    get(o: any) { return o.#v; }
    has(o: any) { return #v in o; }
  }
  return { A, B } as any;
}
function use(tag: string) {
  const p = make(tag), q = make(`${tag}'`), a = new p.B(), b = new q.B();
  let errors = 0;
  for (let i = 0; i < 2000; i++) {
    a.m(i); b.m(i); a.get(a); b.get(b);
    if (a.has(b) || !a.has(a)) errors++;
  }
  let other = "";
  try { other = a.get(b); } catch (e) { other = (e as Error).constructor.name; }
  p.A.prototype.m = () => "changed";
  return [a.m(1), b.m(1), a.get(a), b.get(b), other, errors].join(" ");
}

if (isMainThread) {
  const before = use("main");
  const worker = new Worker(new URL(import.meta.url), { workerData: "worker" });
  const during = use("during");
  worker.on("message", (message) => {
    console.log(before);
    console.log(during);
    console.log(message);
    console.log(use("after"));
  });
} else {
  parentPort!.postMessage(use(workerData));
}
