// parity-gc: verify
// parity-env: PHEAP_FULL_EVERY=3
// What the state of an async resource holds (its AsyncLocalStorage stores, its resource) is there
// when its callback runs, and stays there when the callback hands it on and the resource is done.
import { AsyncLocalStorage, AsyncResource, createHook, executionAsyncResource } from "node:async_hooks";

type Store = { id: number; list: (number | string)[] };
const storage = new AsyncLocalStorage<Store>();
let inits = 0;
const hook = createHook({ init() { inits++; } }).enable();
const N = 600;

const make = (id: number): Store => ({ id, list: [id, id + 1, "s" + id] });
const wrong = (s: Store | undefined, id: number): boolean =>
  !s || s.id !== id || s.list.length !== 3 || s.list[1] !== id + 1 || s.list[2] !== "s" + id;

let keep: object[] = [];
function churn(round: number, count: number): number {
  let n = 0;
  keep = [];
  for (let i = 0; i < count; i++) {
    const o = { x: i, y: { z: round, w: [i] } };
    if (i % 2 === 0) keep.push(o);
    n += o.y.w[0];
  }
  return n;
}

const resources: AsyncResource[] = [];
const stash: (Store | undefined)[] = [];
const seen: object[] = [];
let fired = 0;
let bad = 0;
const timers = new Promise<void>((resolve) => {
  for (let i = 0; i < N; i++) {
    storage.run(make(i), () => { resources.push(new AsyncResource("Held")); });
    storage.run(make(i + N), () => {
      setTimeout(() => {
        // The timer's state goes with this callback: the array is all that names the store then.
        stash[i] = storage.getStore();
        seen[i] = executionAsyncResource();
        if (i % 50 === 0) churn(i, 20000);
        if (++fired === N) resolve();
      }, 20);
    });
  }
});
let total = 0;
for (let r = 0; r < 20; r++) total += churn(r, 60000) % 7;
await timers;
for (let r = 0; r < 20; r++) total += churn(r, 60000) % 7;

for (let i = 0; i < N; i++) {
  resources[i].runInAsyncScope(() => { if (wrong(storage.getStore(), i)) bad++; });
}
console.log("resources", N, "wrong", bad);
let lost = 0;
for (let i = 0; i < N; i++) if (wrong(stash[i], i + N) || typeof seen[i] !== "object") lost++;
console.log("timers", fired, "wrong", lost);
hook.disable();
console.log(inits >= 2 * N, total);
