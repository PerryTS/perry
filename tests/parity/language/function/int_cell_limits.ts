// R-INT-CELL: the int32 limits, -1, 0 and -1330639093 (whose int word equals
// an internal poison word) go through a cell, then out of it into a field,
// an array element and a Worker message, and back.
import { Worker } from "node:worker_threads";
function make() {
  let v = 0;
  const set = (k: number) => {
    switch (k) {
      case 0: v = -1330639093; break;
      case 1: v = -1; break;
      case 2: v = 0; break;
      case 3: v = 2147483647; break;
      default: v = -2147483648; break;
    }
  };
  const get = () => v;
  const isPoison = () => v === -1330639093;
  return { set, get, isPoison };
}
const m = make();
const out: number[] = [];
const box: { f: number } = { f: 1 };
for (let k = 0; k < 5; k++) {
  m.set(k);
  box.f = m.get();
  out.push(m.get());
  console.log(k, m.get(), box.f, out[k], m.isPoison(), typeof m.get(), m.get() + 1);
}
console.log(out.join(","), out.reduce((a, b) => a + b, 0));
const worker = new Worker(new URL("./fixtures/int_cell_worker.ts", import.meta.url));
await new Promise<void>((resolve) => {
  worker.on("message", (value: any) => {
    console.log("worker", JSON.stringify(value));
    resolve();
  });
  worker.postMessage(out);
});
await worker.terminate();
