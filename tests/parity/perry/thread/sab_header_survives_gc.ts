// #10925 smoke test (NOT a proof): the SAB's `GcHeader` must survive heavy multi-thread collection.
import { spawn } from "perry/thread";
const sab = new SharedArrayBuffer(64);
const cell = new Int32Array(sab);
cell[0] = 0;
function churn(rounds: number): void {
  for (let r = 0; r < rounds; r++) {
    let junk: any[] = [];
    for (let i = 0; i < 20000; i++) junk.push({ a: i, b: [i, i + 1], c: "s" + i });
    junk = [];
    Atomics.add(cell, 0, 1);
  }
}
async function main() {
  const w1 = spawn(() => {
    const v = new Int32Array(sab);
    for (let r = 0; r < 40; r++) {
      let j: any[] = [];
      for (let i = 0; i < 20000; i++) j.push({ x: i, y: "" + i });
      j = [];
      Atomics.add(v, 1, 1);
    }
    return Atomics.load(v, 1);
  });
  const w2 = spawn(() => {
    const v = new Int32Array(sab);
    for (let r = 0; r < 40; r++) {
      let j: any[] = [];
      for (let i = 0; i < 20000; i++) j.push([i, i, i]);
      j = [];
      Atomics.add(v, 2, 1);
    }
    return Atomics.load(v, 2);
  });
  churn(40);
  const a = await w1;
  const b = await w2;
  // Every worker's and the main thread's Atomics counters landed in the one
  // shared buffer, and the buffer is still a SharedArrayBuffer afterwards.
  console.log("main", Atomics.load(cell, 0));
  console.log("w1", a, "w2", b);
  console.log("shared-w1", Atomics.load(cell, 1), "shared-w2", Atomics.load(cell, 2));
  console.log("brand", Object.prototype.toString.call(sab));
  console.log("isArray", Array.isArray(sab));
  console.log("len", sab.byteLength);
}
main();
