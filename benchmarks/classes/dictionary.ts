// sizes: 500 3500
// operation: one word counted in an object, 1000 per unit
const N = Number(process.argv[2] ?? 1);
const words: string[] = [];
for (let i = 0; i < 1000; i++) words.push("word" + ((i * 17) % 211));
let sum = 0;
for (let r = 0; r < N; r++) {
  const c: Record<string, number> = {};
  for (const w of words) c[w] = (c[w] ?? 0) + 1;
  for (const [k, v] of Object.entries(c)) sum += k.length * v;
}
console.log(sum);
