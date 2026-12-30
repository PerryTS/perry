// sizes: 1000 7000
// operation: one array of 10 copied with spread and one item more, 1000 per unit
const N = Number(process.argv[2] ?? 1);
const base = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
let sum = 0;
for (let r = 0; r < N; r++) for (let i = 0; i < 1000; i++) { const a = [...base, i]; sum += a.length + a[10]; }
console.log(sum);
