// sizes: 5000 35000
// operation: one value of a generator, 1000 per unit
const N = Number(process.argv[2] ?? 1);
function* count(n: number) { for (let i = 0; i < n; i++) yield i; }
let sum = 0;
for (let r = 0; r < N; r++) for (const v of count(1000)) sum += v;
console.log(sum);
