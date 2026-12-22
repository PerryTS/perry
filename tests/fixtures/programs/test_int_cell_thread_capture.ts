// R-INT-CELL across perry/thread: a closure that captures bindings of a scope
// object crosses to a worker with the object's slot words. An int cell's word
// is not a NaN-boxed value; it arrives as the same int, the worker updates its
// own copy, and the sender's cells are untouched.
//
// perry-only (`perry/thread` has no Node equivalent).
import { spawn } from "perry/thread";

function makeCounter(start: number, label: string) {
  let n = start | 0; // int cell: captured, written, always int32
  let neg = -start | 0;
  let name = label; // a string in the same scope object
  const step = (by: number) => {
    n = (n + by) | 0;
    neg = (neg - by) | 0;
    name = name + ".";
    return n * 1000 + neg + name.length;
  };
  const read = () => `${name}:${n}:${neg}`;
  return { step, read };
}

async function main() {
  const c = makeCounter(41, "c");
  c.step(1);
  console.log("before", c.read());
  const step = c.step;
  const inWorker = await spawn(() => [step(8), step(-100), step(0)].join("|"));
  console.log("worker", inWorker);
  console.log("after", c.read());
  // -1330639093 is the int whose tagged cell word equals a reserved runtime pattern.
  const edge = makeCounter(-1330639093, "poison");
  const big = makeCounter(2147483647, "max");
  const es = edge.step, bs = big.step, er = edge.read, br = big.read;
  console.log(await spawn(() => er() + " " + br()));
  console.log(await spawn(() => es(0) + " " + bs(1) + " " + es(-5)));
  console.log("end", c.read(), edge.read(), big.read());
}
main();
