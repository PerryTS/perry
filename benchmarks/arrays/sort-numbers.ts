// sizes: 500 3000
// operation: one array of 1000 numbers sorted
const N = Number(process.argv[2] ?? 1);
let seed = 1;
const base: number[] = [];
for (let i = 0; i < 1000; i++) { seed = (seed * 1103515245 + 12345) % 2147483648; base.push(seed); }
let sum = 0;
for (let r = 0; r < N; r++) { const a = base.slice(); a.sort((x, y) => x - y); sum += a[r % 1000] % 1000; }
console.log(sum);
