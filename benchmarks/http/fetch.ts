// sizes: 500 4000
// operation: one request of fetch with a JSON answer
// peer: serve
const N = Number(process.argv[2] ?? 1);
let sum = 0;
for (let i = 0; i < N; i++) { const r = await fetch(`http://127.0.0.1:${process.argv[3]}/item/${i}`); const v = await r.json() as { id: number; name: string }; sum += v.name.length + r.status; }
console.log(sum);
process.exit(0);
