// sizes: 4000 32000
// operation: one entry read with for of over a Map, 1000 per unit
const N = Number(process.argv[2] ?? 1);
const m = new Map<string, number>();
for (let i = 0; i < 1000; i++) m.set("user:" + i, i);
let sum = 0;
for (let r = 0; r < N; r++) for (const [k, v] of m) sum += k.length + v;
console.log(sum);
