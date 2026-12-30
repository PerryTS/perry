// sizes: 500 4000
// operation: one object that lives for a while, 1000 per unit
// Lists of 1,000 objects that live until their list is summed, beside a cache that never dies.
const N = Number(process.argv[2] ?? 1);
type Item = { v: number; w: number };
const cache = new Map<number, Item[]>();
let sum = 0;
for (let r = 0; r < N; r++) {
  const keep: Item[] = [];
  for (let i = 0; i < 1000; i++) keep.push({ v: r + i, w: i });
  for (const item of keep) sum += item.v + item.w;
  cache.set(r % 100, keep);
}
console.log(sum, cache.size);
