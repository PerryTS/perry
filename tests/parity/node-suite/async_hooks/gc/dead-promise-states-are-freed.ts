// parity-node-argv: --expose-gc
// While async hooks are on, each promise owns a state that names it by a WeakRef. A full
// collection frees that WeakRef with its promise, also when it is old by then: the heap does
// not grow with the promises a program has made.
import { createHook } from "node:async_hooks";

const full = (globalThis as { gc?: () => void }).gc;
const hook = createHook({ init() {} }).enable();
let sum = 0;
let before = 0;
for (let round = 0; round < 60; round++) {
  const chains: Promise<{ i: number }>[] = [];
  for (let i = 0; i < 500; i++) {
    chains.push(Promise.resolve({ i }).then((o) => ({ i: o.i + round })));
  }
  for (const o of await Promise.all(chains)) sum += o.i;
  full?.();
  if (round === 9) before = process.memoryUsage().heapUsed;
}
const grown = process.memoryUsage().heapUsed - before;
hook.disable();
console.log("chains", sum);
console.log("bounded", grown < 1_000_000);
