// parity-node-argv: --expose-gc
// The values of a WeakMap's live keys are there after every collection, whoever holds the key:
// an array that is old, only the map itself through another pair, a promise, a function.
import { createHook } from "node:async_hooks";
const full = (globalThis as { gc?: () => void }).gc;
const N = 300;
const hook = createHook({ init() {} }).enable();
const map = new WeakMap<object, { n: number; s: string; key?: object }>();
const other = new WeakMap<object, object>();
const roots: object[] = [];
const heads: object[] = [];
const promises: Promise<number>[] = [];
const closures: (() => number)[] = [];
let bad = 0;
const value = (n: number, key?: object) => ({ n, s: "v" + n, key });
function add(round: number, i: number) {
  const n = round * N + i;
  const key = { n };
  map.set(key, value(n, key));
  roots.push(key);
  // A chain: head -> link -> link -> end, each named only by the pair before it.
  const head = { h: n };
  let at: object = head;
  for (let d = 0; d < 4; d++) {
    const next = { d, n };
    (d & 1 ? map : other).set(at, d & 1 ? Object.assign(value(n), { key: next }) : next);
    at = next;
  }
  map.set(at, value(n + 7));
  heads.push(head);
  const p = Promise.resolve(n);
  map.set(p, value(n, p));
  promises.push(p);
  const a = n, b = n + 1, c = n + 2, d = n + 3, e = n + 4, f = n + 5, g = n + 6, h = n + 7;
  const fn = () => a + b + c + d + e + f + g + h;
  map.set(fn, value(n, fn));
  closures.push(fn);
  // Dead at once: the pair's value names the key.
  const dead = { n };
  map.set(dead, value(n, dead));
}
function check() {
  const ok = (k: object, n: number, self: boolean) => {
    const v = map.get(k);
    if (!v || v.n !== n || v.s !== "v" + n || (self && v.key !== k)) bad++;
  };
  for (let n = 0; n < roots.length; n++) {
    ok(roots[n], n, true);
    ok(promises[n], n, true);
    ok(closures[n], n, true);
    if (closures[n]() !== 8 * n + 28) bad++;
    let at: object | undefined = heads[n];
    for (let d = 0; d < 4 && at; d++) at = d & 1 ? map.get(at)?.key : other.get(at);
    if (!at) bad++;
    else ok(at, n + 7, false);
  }
}
let churn: object[] = [];
for (let round = 0; round < 12; round++) {
  for (let i = 0; i < N; i++) add(round, i);
  for (let i = 0; i < 20000; i++) churn.push({ i });
  churn = [];
  if (round % 3 === 2) full?.();
  await new Promise((r) => setTimeout(r, 0));
  for (let i = 0; i < 20000; i++) churn.push({ i });
  churn = [];
  // Read late only, so that a value freed in between has been reused.
  if (round % 4 === 3) check();
}
hook.disable();
console.log("bad", bad, "keys", roots.length);
