// parity-gc: verify
// While async hooks are on, a promise is a malloc object. A settled one names its value and its
// reactions, so it may be a remembered parent when it dies: a full collection must take it off
// the list before it frees it.
import { createHook } from "node:async_hooks";

const full = (globalThis as { gc?: () => void }).gc;
const hook = createHook({ init() {} }).enable();
let sum = 0;
for (let round = 0; round < 20; round++) {
  const chains: Promise<{ i: number }>[] = [];
  for (let i = 0; i < 200; i++) {
    chains.push(Promise.resolve({ i }).then((o) => ({ i: o.i + round })));
  }
  for (const o of await Promise.all(chains)) sum += o.i;
  full?.();
}
hook.disable();
console.log("chains", sum);
