// sizes: 500 3000
// operation: one Date made and written as ISO text, 1000 per unit
const N = Number(process.argv[2] ?? 1);
let sum = 0;
for (let r = 0; r < N; r++) for (let i = 0; i < 1000; i++) { const d = new Date(1700000000000 + i * 86400000 + r); sum += d.toISOString().length + d.getUTCDate(); }
console.log(sum);
