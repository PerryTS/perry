// sizes: 300 1800
// operation: one Map entry set, iterated and looked up by number, 1000 per unit
const N = Number(process.argv[2] ?? 1);
let sum = 0;
for (let r = 0; r < N; r++) {
  const m = new Map<number, number>();
  for (let i = 0; i < 1000; i++) m.set(i * 3, i);
  for (const [k, v] of m) sum += k + v;
  for (let i = 0; i < 1000; i++) if (m.has(i)) sum++;
}
console.log(sum);
