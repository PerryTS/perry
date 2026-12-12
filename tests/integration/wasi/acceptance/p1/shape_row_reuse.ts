import { collect } from "perry/gc";
// Every object that gains a Symbol key gets a shape of its own, and each shape
// holds a row of the 32-bit target's fixed-size shape table until it retires.
// The live set here is a single object, so the table must not run out however
// many shapes the loop has minted: retired rows are reused, not abandoned.
const iterations = 200000;
for (let i = 0; i < iterations; i++) {
  const o: any = {};
  o[Symbol("s")] = 1;
  if (i % 1000 === 0) collect();
}
console.log("done", iterations);
