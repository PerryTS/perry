// sizes: 1000 8000
// operation: filter, map and reduce over 1000 objects
const N = Number(process.argv[2] ?? 1);
interface Item { id: number; price: number; tag: string }
const items: Item[] = [];
for (let i = 0; i < 1000; i++) items.push({ id: i, price: (i * 37) % 100, tag: i % 3 ? "a" : "b" });
let sum = 0;
for (let r = 0; r < N; r++) {
  const min = r % 50;
  sum += items.filter((x) => x.price > min).map((x) => ({ id: x.id, total: x.price * 2 })).reduce((s, x) => s + x.total, 0);
}
console.log(sum);
