// sizes: 50000 500000
// operation: one key looked up in a full cache
import { LRUCache } from "lru-cache";
const N = Number(process.argv[2] ?? 1);
const cache = new LRUCache<string, number>({ max: 1000 });
const keys: string[] = [];
for (let i = 0; i < 5000; i++) keys.push("key:" + (i % 1500));
let sum = 0;
for (let r = 0; r < N; r++) {
  const key = keys[(r * 7919) % 5000];
  const hit = cache.get(key);
  if (hit === undefined) cache.set(key, r); else sum += hit % 1000;
}
console.log(sum);
