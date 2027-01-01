// parity-gc: verify
// As dead-promises-leave-the-remembered-list.ts, for the promises of async functions: some
// return, some throw, and the ones of the last round stay alive over a full collection.
import { createHook } from "node:async_hooks";

const full = (globalThis as { gc?: () => void }).gc;
const hook = createHook({ init() {} }).enable();
async function step(i: number): Promise<{ i: number }> {
  const box = await Promise.resolve({ i, s: "s" + i });
  if (i % 5 === 0) throw new Error(box.s);
  return { i: box.i + box.s.length };
}
let sum = 0;
let thrown = 0;
let last: Promise<{ i: number } | null>[] = [];
for (let round = 0; round < 20; round++) {
  last = [];
  for (let i = 0; i < 200; i++) last.push(step(i).catch(() => (thrown++, null)));
  await last[199];
  full?.();
}
for (const o of await Promise.all(last)) sum += o ? o.i : 0;
hook.disable();
console.log("async functions", sum, thrown);
