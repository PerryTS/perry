// parity-gc: verify
// parity-env: PHEAP_FULL_EVERY=3
// The store of an AsyncLocalStorage that only a pending reaction holds is there when the reaction
// runs, however many collections ran in between.
import { AsyncLocalStorage } from "node:async_hooks";

type Store = { id: number; list: (number | string)[] };
const outer = new AsyncLocalStorage<Store>();
const inner = new AsyncLocalStorage<Store>();
const N = 1500;
const resolvers: Array<(v: number) => void> = [];
let done = 0;
let bad = 0;

const make = (id: number): Store => ({ id, list: [id, id + 1, "s" + id] });
const wrong = (s: Store | undefined, id: number): boolean =>
  !s || s.id !== id || s.list.length !== 3 || s.list[1] !== id + 1 || s.list[2] !== "s" + id;

function arm(i: number): void {
  const p = new Promise<number>((resolve) => { resolvers.push(resolve); });
  outer.run(make(i), () => {
    inner.run(make(i + N), () => {
      p.then((v) => {
        done++;
        if (v !== i || wrong(outer.getStore(), i) || wrong(inner.getStore(), i + N)) bad++;
      });
    });
  });
}

let keep: object[] = [];
function churn(round: number): number {
  let n = 0;
  keep = [];
  for (let i = 0; i < 60000; i++) {
    const o = { x: i, y: { z: round, w: [i] } };
    if (i % 2 === 0) keep.push(o);
    n += o.y.w[0];
  }
  return n;
}

const bound = outer.run(make(-7), () => AsyncLocalStorage.snapshot());
for (let i = 0; i < N; i++) arm(i);
let total = 0;
for (let r = 0; r < 30; r++) {
  total += churn(r) % 7;
  await null;
}
for (let i = 0; i < N; i++) resolvers[i](i);
await new Promise((r) => setTimeout(r, 5));
console.log("reactions", done, "wrong", bad);
console.log("snapshot", bound(() => JSON.stringify(outer.getStore())));
console.log(total, keep.length);
