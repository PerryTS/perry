// sizes: 400 3200
// operation: one Date made from an ISO text, 1000 per unit
const N = Number(process.argv[2] ?? 1);
const texts = Array.from({ length: 1000 }, (_, i) => new Date(1700000000000 + i * 86461000).toISOString());
let sum = 0;
for (let r = 0; r < N; r++) for (const t of texts) sum += new Date(t).getTime() % 1009;
console.log(sum);
