// sizes: 500 3500
// operation: one Map entry set and read by text, 1000 per unit
const N = Number(process.argv[2] ?? 1);
const keys: string[] = [];
for (let i = 0; i < 1000; i++) keys.push("user:" + i);
let sum = 0;
for (let r = 0; r < N; r++) {
  const m = new Map<string, number>();
  for (let i = 0; i < 1000; i++) m.set(keys[i], i);
  for (let i = 0; i < 1000; i++) sum += m.get(keys[(i * 7) % 1000])!;
}
console.log(sum);
